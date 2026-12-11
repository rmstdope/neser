import { describe, expect, it } from "vitest";

import type { ConsoleKind } from "../console/consoles";
import type { KeyBindingRow } from "../input/key_bindings";
import { hostCartridgeSave, hostDebugger, hostSaveState, inputCore, type CreateOptions, type HostInput, type HostRequest } from "./game_host";
import { createInPageHost, type HostCore } from "./in_page_host";

/** A core that records every call made on it, with the answers a test gives it. */
function fakeCore(answers: Record<string, unknown> = {}) {
    const calls: string[] = [];
    const answer = (name: string, args: unknown[], fallback: unknown) => {
        calls.push(`${name}(${args.join(",")})`);
        const key = `${name}(${args.join(",")})`;
        if (key in answers) return answers[key];
        if (name in answers) {
            const value = answers[name];
            return typeof value === "function" ? (value as (...a: unknown[]) => unknown)(...args) : value;
        }
        return fallback;
    };
    const core = new Proxy({} as Record<string, unknown>, {
        get(_target, name: string) {
            if (name === "then") return undefined;
            if (name in answers && answers[name] === undefined) return undefined;
            const fallbacks: Record<string, unknown> = {
                frame_rate_hz: 60,
                screen_width: 256,
                screen_height: 240,
                render_frame_rgba: new Uint8Array([1, 2, 3, 4]),
                render_frame_rgb: new Uint8Array([9, 9, 9]),
                get_audio_samples: new Float32Array([0.5]),
                drain_toasts: [],
                debugger_take_stop: false,
                set_snes_button: false,
            };
            return (...args: unknown[]) => answer(name, args, fallbacks[name]);
        },
    });
    return { core: core as unknown as HostCore, calls };
}

function hostWith(cores: Partial<Record<ConsoleKind, ReturnType<typeof fakeCore>>>) {
    const made: Array<{ kind: ConsoleKind; options: CreateOptions }> = [];
    const host = createInPageHost((kind, options) => {
        made.push({ kind, options });
        const fake = cores[kind];
        if (!fake) throw new Error(`no fake for ${kind}`);
        return fake.core;
    });
    return { host, made };
}

describe("the in-page game host", () => {
    it("creates the console it is asked for and answers with its facts", async () => {
        const nes = fakeCore({ frame_rate_hz: 60.0988, screen_width: 240, screen_height: 224 });
        const { host, made } = hostWith({ nes });
        const facts = await host.request({ type: "create", kind: "nes", options: {} });
        expect(made).toEqual([{ kind: "nes", options: {} }]);
        expect(facts).toMatchObject({ kind: "nes", frameRateHz: 60.0988, screenWidth: 240, screenHeight: 224 });
        expect(host.facts()).toEqual(facts);
    });

    it("counts the cores it was given and dropped, so a call can say which core it was made for", async () => {
        const { host } = hostWith({ nes: fakeCore(), gb: fakeCore() });
        const before = host.generation();
        await host.request({ type: "create", kind: "nes", options: {} });
        const nes = host.generation();
        await host.request({ type: "runFrame", watchStops: false });
        expect(host.generation()).toBe(nes);
        await host.request({ type: "create", kind: "gb", options: {} });
        await host.request({ type: "drop" });
        expect(new Set([before, nes, host.generation()]).size).toBe(3);
    });

    it("frees the core it replaces", async () => {
        const first = fakeCore();
        const { host } = hostWith({ nes: first, gb: fakeCore() });
        await host.request({ type: "create", kind: "nes", options: {} });
        await host.request({ type: "create", kind: "gb", options: {} });
        expect(first.calls).toContain("free()");
        expect(host.facts()?.kind).toBe("gb");
    });

    it("keeps going when the core it replaces panicked and cannot be freed", async () => {
        const broken = fakeCore({
            free: () => {
                throw new Error("unreachable");
            },
        });
        const { host } = hostWith({ nes: broken, gb: fakeCore() });
        await host.request({ type: "create", kind: "nes", options: {} });
        await expect(host.request({ type: "create", kind: "gb", options: {} })).resolves.toMatchObject({ kind: "gb" });
    });

    it("delivers a frame with the sound made during it and the facts after it", async () => {
        const nes = fakeCore({ get_audio_samples: new Float32Array([0.25, -0.25]) });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        const delivery = await host.request({ type: "runFrame", watchStops: false });
        expect([...delivery.frame]).toEqual([1, 2, 3, 4]);
        expect(delivery.audio).toEqual({ channels: 1, samples: new Float32Array([0.25, -0.25]) });
        expect(delivery.stopped).toBe(false);
        expect(delivery.facts.kind).toBe("nes");
        expect(nes.calls).not.toContain("debugger_take_stop()");
    });

    it("draws a Game Boy Advance frame as RGB with its stereo sound", async () => {
        const gba = fakeCore({ get_audio_samples_stereo: new Float32Array([0.1, 0.2]) });
        const { host } = hostWith({ gba });
        await host.request({ type: "create", kind: "gba", options: {} });
        const delivery = await host.request({ type: "runFrame", watchStops: false });
        expect([...delivery.frame]).toEqual([9, 9, 9]);
        expect(delivery.audio.channels).toBe(2);
    });

    it("draws the picture again where the debugger stopped the game", async () => {
        let frames = 0;
        const snes = fakeCore({
            render_frame_rgba: () => new Uint8Array([++frames]),
            debugger_take_stop: true,
        });
        const { host } = hostWith({ snes });
        await host.request({ type: "create", kind: "snes", options: {} });
        const delivery = await host.request({ type: "runFrame", watchStops: true });
        expect(delivery.stopped).toBe(true);
        expect([...delivery.frame]).toEqual([2]);
    });

    it("passes the core's own refusal back, with the notes the core made", async () => {
        const nes = fakeCore({
            load_rom: () => {
                throw "Mapper 999 is not supported";
            },
            drain_toasts: ["a note"],
        });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        const loaded = await host.request({ type: "load", rom: new Uint8Array([1]), name: "x.nes", firmware: null });
        expect(loaded.error).toBe("Mapper 999 is not supported");
        expect(loaded.toasts).toEqual(["a note"]);
    });

    it("passes back the error of a core that panicked while loading", async () => {
        const panic = new Error("unreachable");
        const nes = fakeCore({
            load_rom: () => {
                throw panic;
            },
            drain_toasts: () => {
                throw new Error("recursive use of an object");
            },
        });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        const loaded = await host.request({ type: "load", rom: new Uint8Array([1]), name: "x.nes", firmware: null });
        expect(loaded.error).toBe(panic);
        expect(loaded.toasts).toEqual([]);
    });

    it("gives a DSP game its firmware before it loads", async () => {
        const snes = fakeCore();
        const { host } = hostWith({ snes });
        await host.request({ type: "create", kind: "snes", options: {} });
        const image = new Uint8Array([7]);
        const loaded = await host.request({ type: "load", rom: new Uint8Array([1]), name: "pilot.sfc", firmware: { chip: "dsp1", image } });
        expect(loaded.error).toBeNull();
        const firmwareAt = snes.calls.indexOf("set_dsp_firmware(dsp1,7)");
        expect(firmwareAt).toBeGreaterThanOrEqual(0);
        expect(firmwareAt).toBeLessThan(snes.calls.indexOf("load_rom(1,pilot.sfc)"));
    });

    it("tries a file on a core of its own, leaving the running one alone", async () => {
        const running = fakeCore();
        const trial = fakeCore({
            load_rom: () => {
                throw "Not a Game Boy file";
            },
        });
        let n = 0;
        const host = createInPageHost(() => (n++ === 0 ? running.core : trial.core));
        await host.request({ type: "create", kind: "nes", options: {} });
        const tried = await host.request({ type: "tryLoad", kind: "gb", rom: new Uint8Array([1]), name: "x.gb" });
        expect(tried.error).toBe("Not a Game Boy file");
        expect(trial.calls).toContain("free()");
        expect(running.calls.filter((c) => c.startsWith("load_rom"))).toEqual([]);
        await host.request({ type: "runFrame", watchStops: false });
        expect(running.calls).toContain("render_frame_rgba()");
    });

    it("tries the firmware, then the file, then the moment it is to start from", async () => {
        const running = fakeCore();
        const trial = fakeCore();
        let n = 0;
        const host = createInPageHost(() => (n++ === 0 ? running.core : trial.core));
        await host.request({ type: "create", kind: "snes", options: {} });
        const tried = await host.request({
            type: "tryLoad",
            kind: "snes",
            rom: new Uint8Array([1]),
            name: "pilot.sfc",
            firmware: { chip: "dsp1", image: new Uint8Array([7]) },
            state: new Uint8Array([5]),
        });
        expect(tried.error).toBeNull();
        expect(trial.calls.filter((c) => !c.startsWith("free"))).toEqual(["set_dsp_firmware(dsp1,7)", "load_rom(1,pilot.sfc)", "load_state_bytes(5)"]);
        expect(trial.calls).toContain("free()");
        expect(running.calls.filter((c) => c.startsWith("load"))).toEqual([]);
    });

    it("reports a moment the tried game cannot start from", async () => {
        const trial = fakeCore({
            load_state_bytes: () => {
                throw new Error("not this game's state");
            },
        });
        const host = createInPageHost(() => trial.core);
        const tried = await host.request({ type: "tryLoad", kind: "nes", rom: new Uint8Array([1]), name: "x.nes", state: new Uint8Array([5]) });
        expect(tried.error).toEqual(new Error("not this game's state"));
    });

    describe("playing together", () => {
        it("sets both pads on every NES button, runs one frame and answers its picture", async () => {
            const nes = fakeCore();
            const { host } = hostWith({ nes });
            await host.request({ type: "create", kind: "nes", options: {} });
            const played = await host.request({ type: "playFrame", pad1: 0b1, pad2: 0b1000_0000, hash: false });
            expect([...played.frame]).toEqual([1, 2, 3, 4]);
            expect(played.hash).toBeNull();
            const buttons = nes.calls.filter((c) => c.startsWith("set_button"));
            expect(buttons).toHaveLength(16);
            expect(buttons).toContain("set_button(1,0,true)");
            expect(buttons).toContain("set_button(1,7,false)");
            expect(buttons).toContain("set_button(2,0,false)");
            expect(buttons).toContain("set_button(2,7,true)");
            expect(nes.calls.indexOf("render_frame_rgba()")).toBeGreaterThan(nes.calls.lastIndexOf("set_button(2,7,true)"));
            expect(nes.calls).not.toContain("state_hash()");
        });

        it("sets all twelve SNES buttons", async () => {
            const snes = fakeCore();
            const { host } = hostWith({ snes });
            await host.request({ type: "create", kind: "snes", options: {} });
            await host.request({ type: "playFrame", pad1: 1 << 11, pad2: 0, hash: false });
            expect(snes.calls.filter((c) => c.startsWith("set_button"))).toHaveLength(24);
            expect(snes.calls).toContain("set_button(1,11,true)");
        });

        it("answers the state hash after the frame when asked, the picture kept whole", async () => {
            const view = new Uint8Array([1, 2, 3, 4]);
            const nes = fakeCore({
                render_frame_rgba: () => view,
                // Hashing may grow wasm memory, which empties a view of it.
                state_hash: () => {
                    view.fill(0);
                    return 0xbeef;
                },
            });
            const { host } = hostWith({ nes });
            await host.request({ type: "create", kind: "nes", options: {} });
            const played = await host.request({ type: "playFrame", pad1: 0, pad2: 0, hash: true });
            expect(played.hash).toBe(0xbeef);
            expect([...played.frame]).toEqual([1, 2, 3, 4]);
            expect(nes.calls.indexOf("state_hash()")).toBeGreaterThan(nes.calls.indexOf("render_frame_rgba()"));
        });
    });

    it("resets, mutes and sets the sound's rate on the core", async () => {
        const n64 = fakeCore();
        const { host } = hostWith({ n64 });
        await host.request({ type: "create", kind: "n64", options: {} });
        await host.request({ type: "reset", soft: true });
        await host.request({ type: "setMuted", muted: true });
        expect(await host.request({ type: "setAudioSampleRate", rate: 48000 })).toBe(true);
        expect(n64.calls).toEqual(expect.arrayContaining(["reset(true)", "set_audio_muted(true)", "set_audio_sample_rate(48000)"]));
    });

    it("reads the facts again on request, after the core changed behind its back", async () => {
        let rate = 59.7;
        const { host } = hostWith({ gb: fakeCore({ frame_rate_hz: () => rate }) });
        await host.request({ type: "create", kind: "gb", options: {} });
        rate = 60;
        expect(host.facts()?.frameRateHz).toBe(59.7);
        expect((await host.request({ type: "facts" }))?.frameRateHz).toBe(60);
        expect(host.facts()?.frameRateHz).toBe(60);
    });

    it("forgets a core that is dropped", async () => {
        const { host } = hostWith({ nes: fakeCore() });
        await host.request({ type: "create", kind: "nes", options: {} });
        await host.request({ type: "drop" });
        expect(host.facts()).toBeNull();
        await expect(host.request({ type: "runFrame", watchStops: false })).rejects.toThrow(/no core/);
    });
});

describe("the host's input", () => {
    it("answers the core's device questions from its facts, refreshed after every input", async () => {
        let zapper = false;
        const nes = fakeCore({ is_zapper_active: (port: number) => port === 2 && zapper });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        const input = inputCore(host);
        expect(input.is_zapper_active(2)).toBe(false);
        zapper = true;
        input.set_mouse_x_position(10);
        expect(input.is_zapper_active(2)).toBe(true);
        expect(input.is_zapper_active(1)).toBe(false);
    });

    it("sends a setter to the core as a message, in order", async () => {
        const snes = fakeCore();
        const { host } = hostWith({ snes });
        await host.request({ type: "create", kind: "snes", options: {} });
        const input = inputCore(host);
        input.set_button(1, 4, true);
        input.set_superscope_position(2, 100, 50);
        input.add_mouse_motion(3, -2, 512, 448);
        expect(snes.calls.filter((c) => /^(set_button|set_superscope|add_mouse)/.test(c))).toEqual([
            "set_button(1,4,true)",
            "set_superscope_position(2,100,50)",
            "add_mouse_motion(3,-2,512,448)",
        ]);
    });

    it("ignores a call the core does not have", async () => {
        const gb = fakeCore({ set_stick: undefined });
        const { host } = hostWith({ gb });
        await host.request({ type: "create", kind: "gb", options: {} });
        expect(() => host.post({ type: "call", method: "set_stick", args: [1, 1] })).not.toThrow();
    });

    it("presses an SNES pad in an NES port, and the NES button when the port holds none", async () => {
        const nes = fakeCore({ set_snes_button: (port: number) => port === 1 });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        host.post({ type: "snesPadButton", port: 1, legacyButton: 0, pressed: true, nesFallback: 1 });
        host.post({ type: "snesPadButton", port: 2, legacyButton: 0, pressed: true, nesFallback: 1 });
        expect(nes.calls.filter((c) => /^set_(snes_)?button/.test(c))).toEqual([
            "set_snes_button(1,0,true)",
            "set_snes_button(2,0,true)",
            "set_button(2,1,true)",
        ]);
    });

    it("leaves the NES button alone on a port a mouse-like controller holds", async () => {
        const nes = fakeCore({ "is_mouse_emulated_controller(2)": true });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        host.post({ type: "snesPadButton", port: 2, legacyButton: 0, pressed: true, nesFallback: 1 });
        expect(nes.calls.filter((c) => c.startsWith("set_button"))).toEqual([]);
    });

    it("remaps a pad's SNES id for the SNES core, and holds it back on a port a scope or mouse takes", async () => {
        const snes = fakeCore({ "has_superscope_on_port(2)": true });
        const { host } = hostWith({ snes });
        await host.request({ type: "create", kind: "snes", options: {} });
        // Legacy B (0) is the SNES core's B (1).
        host.post({ type: "snesPadButton", port: 1, legacyButton: 0, pressed: true, nesFallback: 1 });
        host.post({ type: "snesPadButton", port: 2, legacyButton: 0, pressed: true, nesFallback: 1 });
        expect(snes.calls.filter((c) => c.startsWith("set_button"))).toEqual(["set_button(1,1,true)"]);
    });

    it("presses the fallback button on a console with no SNES buttons", async () => {
        const gb = fakeCore({ set_snes_button: undefined });
        const { host } = hostWith({ gb });
        await host.request({ type: "create", kind: "gb", options: {} });
        host.post({ type: "snesPadButton", port: 1, legacyButton: 11, pressed: true, nesFallback: null });
        host.post({ type: "snesPadButton", port: 1, legacyButton: 0, pressed: true, nesFallback: 1 });
        expect(gb.calls.filter((c) => c.startsWith("set_button"))).toEqual(["set_button(1,1,true)"]);
    });
});

describe("the host's keys", () => {
    const row = (input: KeyBindingRow["input"], button: number, console = "nes"): KeyBindingRow => ({ key: "x", console, input, player: 1, button });

    it("tries an SNES pad before the NES joypad", async () => {
        const nes = fakeCore({ set_snes_button: false });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        await host.request({ type: "keys", rows: [row("snesPad", 8), row("pad", 0)], ports: [1, 2], pressed: true, repeat: false, debuggerHeld: false });
        expect(nes.calls.filter((c) => /^set_(snes_)?button/.test(c))).toEqual(["set_snes_button(1,8,true)", "set_button(1,0,true)"]);
    });

    it("inserts a coin unless the debugger holds the game", async () => {
        const nes = fakeCore();
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        await host.request({ type: "keys", rows: [row("vsCoin", 0)], ports: [1, 2], pressed: true, repeat: false, debuggerHeld: true });
        await host.request({ type: "keys", rows: [row("vsCoin", 0)], ports: [1, 2], pressed: true, repeat: false, debuggerHeld: false });
        expect(nes.calls.filter((c) => c.startsWith("insert_vs_coin"))).toEqual(["insert_vs_coin(0)"]);
    });

    it("flips a plugged Super Scope's Turbo and says which way", async () => {
        const snes = fakeCore({ "has_superscope_on_port(2)": true, toggle_superscope_turbo: true });
        const { host } = hostWith({ snes });
        await host.request({ type: "create", kind: "snes", options: {} });
        const keyed = await host.request({ type: "keys", rows: [row("scopeTurbo", 0, "snes")], ports: [1, 2], pressed: true, repeat: false, debuggerHeld: false });
        expect(keyed.turbo).toBe(true);
        expect(snes.calls).toContain("toggle_superscope_turbo(2)");
    });

    it("lets a Super Scope's Pause key fall to the pad when no scope is plugged in", async () => {
        const snes = fakeCore();
        const { host } = hostWith({ snes });
        await host.request({ type: "create", kind: "snes", options: {} });
        const keyed = await host.request({ type: "keys", rows: [row("scopePause", 0, "snes"), row("pad", 3, "snes")], ports: [1, 2], pressed: true, repeat: false, debuggerHeld: false });
        expect(keyed.turbo).toBeNull();
        expect(snes.calls.filter((c) => c.startsWith("set_button"))).toEqual(["set_button(1,3,true)"]);
    });
});

describe("saves through the game host", () => {
    it("answers a save state with the core's bytes", async () => {
        const nes = fakeCore({ save_state_bytes: new Uint8Array([7, 8, 9]) });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(await host.request({ type: "saveState" })).toEqual(new Uint8Array([7, 8, 9]));
    });

    it("gives the core a state to load and answers with the facts after it", async () => {
        let width = 256;
        const snes = fakeCore({
            load_state_bytes: () => {
                width = 512;
            },
            frame_width: () => width,
        });
        const { host } = hostWith({ snes });
        await host.request({ type: "create", kind: "snes", options: {} });
        const facts = await host.request({ type: "loadState", bytes: new Uint8Array([1, 2]) });
        expect(snes.calls).toContain("load_state_bytes(1,2)");
        expect(facts.frameWidth).toBe(512);
        expect(host.facts()?.frameWidth).toBe(512);
    });

    it("passes back the core's own error for a state it cannot load", async () => {
        const nes = fakeCore({
            load_state_bytes: () => {
                throw "Not a save state";
            },
        });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        await expect(host.request({ type: "loadState", bytes: new Uint8Array([0]) })).rejects.toBe("Not a save state");
    });

    it("says whether a Game Boy game runs on the Color, and no other console's does", async () => {
        const gb = fakeCore({ is_color: true });
        const nes = fakeCore({ is_color: true });
        const { host } = hostWith({ gb, nes });
        expect((await host.request({ type: "create", kind: "gb", options: {} })).isColor).toBe(true);
        expect((await host.request({ type: "create", kind: "nes", options: {} })).isColor).toBe(false);
    });

    it("hands out the cartridge save only when the game changed it", async () => {
        let changed: Uint8Array | undefined = new Uint8Array([4, 2]);
        const n64 = fakeCore({
            take_changed_cartridge_save: () => {
                const taken = changed;
                changed = undefined;
                return taken;
            },
        });
        const { host } = hostWith({ n64 });
        await host.request({ type: "create", kind: "n64", options: {} });
        expect(await host.request({ type: "takeCartridgeSave" })).toEqual(new Uint8Array([4, 2]));
        expect(await host.request({ type: "takeCartridgeSave" })).toBeNull();
    });

    it("answers no cartridge save for a console that keeps none", async () => {
        const nes = fakeCore({ take_changed_cartridge_save: undefined });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(await host.request({ type: "takeCartridgeSave" })).toBeNull();
    });

    it("puts a kept cartridge save back, refusing one that does not fit", async () => {
        const n64 = fakeCore({
            restore_cartridge_save: (bytes: unknown) => {
                if ((bytes as Uint8Array).length !== 2) throw new Error("wrong size");
            },
        });
        const { host } = hostWith({ n64 });
        await host.request({ type: "create", kind: "n64", options: {} });
        await host.request({ type: "restoreCartridgeSave", bytes: new Uint8Array([1, 2]) });
        expect(n64.calls).toContain("restore_cartridge_save(1,2)");
        await expect(host.request({ type: "restoreCartridgeSave", bytes: new Uint8Array([1]) })).rejects.toThrow("wrong size");
    });

    it("gives the save modules the host in the shapes they take", async () => {
        const n64 = fakeCore({ save_state_bytes: new Uint8Array([5]), take_changed_cartridge_save: new Uint8Array([6]) });
        const { host } = hostWith({ n64 });
        await host.request({ type: "create", kind: "n64", options: {} });
        const states = hostSaveState(host);
        expect(await states.save_state_bytes()).toEqual(new Uint8Array([5]));
        await states.load_state_bytes(new Uint8Array([3]));
        expect(n64.calls).toContain("load_state_bytes(3)");
        const cartridge = hostCartridgeSave(host);
        expect(await cartridge.take_changed_cartridge_save()).toEqual(new Uint8Array([6]));
        await cartridge.restore_cartridge_save(new Uint8Array([9]));
        expect(n64.calls).toContain("restore_cartridge_save(9)");
    });
});

describe("runs through the game host", () => {
    it("carries the core's run in its facts: what it does, its frames and its checkpoint counts", async () => {
        const nes = fakeCore({
            is_autorun_active: true,
            autorun_is_recording: false,
            autorun_is_replaying: true,
            autorun_playback_finished: true,
            autorun_frame_index: 120,
            autorun_total_frames: 600,
            autorun_crc_mismatches: 1,
            autorun_checkpoints_verified: 4,
        });
        const { host } = hostWith({ nes });
        const facts = await host.request({ type: "create", kind: "nes", options: {} });
        expect(facts.run).toEqual({
            active: true,
            recording: false,
            replaying: true,
            finished: true,
            frameIndex: 120,
            totalFrames: 600,
            crcMismatches: 1,
            checkpointsVerified: 4,
        });
    });

    it("reports no run for a core that keeps none", async () => {
        const nes = fakeCore();
        const { host } = hostWith({ nes });
        const facts = await host.request({ type: "create", kind: "nes", options: {} });
        expect(facts.run).toEqual({
            active: false,
            recording: false,
            replaying: false,
            finished: false,
            frameIndex: 0,
            totalFrames: 0,
            crcMismatches: 0,
            checkpointsVerified: 0,
        });
    });

    it("arms a recording and answers with the facts after it", async () => {
        let recording = false;
        const gb = fakeCore({
            start_autorun_recording: () => {
                recording = true;
            },
            is_autorun_active: () => recording,
            autorun_is_recording: () => recording,
        });
        const { host } = hostWith({ gb });
        await host.request({ type: "create", kind: "gb", options: {} });
        const facts = await host.request({ type: "startRecording" });
        expect(gb.calls).toContain("start_autorun_recording()");
        expect(facts.run).toMatchObject({ active: true, recording: true });
        expect(host.facts()?.run.recording).toBe(true);
    });

    it("checks a run without arming it, passing back the core's own refusal", async () => {
        const nes = fakeCore({
            check_autorun_playback: (bytes: unknown) => {
                if ((bytes as Uint8Array).length === 1) throw "Not a run";
            },
        });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        await host.request({ type: "checkReplay", bytes: new Uint8Array([1, 2]), checkpoint: 3, keep: true });
        expect(nes.calls).toContain("check_autorun_playback(1,2,3,true)");
        await expect(host.request({ type: "checkReplay", bytes: new Uint8Array([1]), checkpoint: null, keep: false })).rejects.toBe("Not a run");
        expect(nes.calls.some((call) => call.startsWith("load_autorun_playback"))).toBe(false);
    });

    it("arms a replay from power-on or a checkpoint and answers with the facts after it", async () => {
        let color = false;
        const gb = fakeCore({
            load_autorun_playback: () => {
                // A run recorded on the Color moves the game onto it.
                color = true;
            },
            is_color: () => color,
        });
        const { host } = hostWith({ gb });
        await host.request({ type: "create", kind: "gb", options: {} });
        const facts = await host.request({ type: "loadReplay", bytes: new Uint8Array([5]), checkpoint: null, keep: false });
        expect(gb.calls).toContain("load_autorun_playback(5,-1,false)");
        expect(facts.isColor).toBe(true);
        await host.request({ type: "loadReplay", bytes: new Uint8Array([5]), checkpoint: 2, keep: true });
        expect(gb.calls).toContain("load_autorun_playback(5,2,true)");
    });

    it("passes back the core's own error for a replay it cannot arm", async () => {
        const snes = fakeCore({
            load_autorun_playback: () => {
                throw "Bad checkpoint";
            },
        });
        const { host } = hostWith({ snes });
        await host.request({ type: "create", kind: "snes", options: {} });
        await expect(host.request({ type: "loadReplay", bytes: new Uint8Array([5]), checkpoint: 0, keep: false })).rejects.toBe("Bad checkpoint");
    });

    it("stops a run with the recording's file, and clears one with nothing kept", async () => {
        let active = true;
        const nes = fakeCore({
            stop_autorun: new Uint8Array([8, 9]),
            clear_autorun: () => {
                active = false;
            },
            is_autorun_active: () => active,
        });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(await host.request({ type: "stopRun" })).toEqual(new Uint8Array([8, 9]));
        const facts = await host.request({ type: "clearRun" });
        expect(nes.calls).toContain("clear_autorun()");
        expect(facts.run.active).toBe(false);
    });

    it("answers an empty file when no core keeps a run", async () => {
        const nes = fakeCore({ stop_autorun: undefined });
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(await host.request({ type: "stopRun" })).toEqual(new Uint8Array(0));
    });
});

describe("the host's messages", () => {
    it("are plain data a worker could be sent", () => {
        const requests: HostRequest[] = [
            { type: "create", kind: "gb", options: { cgbColorCorrection: true, originalGamesOnColor: false } },
            { type: "load", rom: new Uint8Array([1]), name: "x.sfc", firmware: { chip: "dsp1", image: new Uint8Array([2]) } },
            { type: "tryLoad", kind: "nes", rom: new Uint8Array([1]), name: "x.nes" },
            { type: "runFrame", watchStops: true },
            { type: "takeAudio" },
            { type: "reset", soft: false },
            { type: "setMuted", muted: true },
            { type: "setAudioSampleRate", rate: 44100 },
            { type: "keys", rows: [{ key: "z", console: "nes", input: "pad", player: 1, button: 0 }], ports: [1], pressed: true, repeat: false, debuggerHeld: false },
            { type: "drop" },
            { type: "facts" },
            { type: "saveState" },
            { type: "loadState", bytes: new Uint8Array([1, 2]) },
            { type: "restoreCartridgeSave", bytes: new Uint8Array([3]) },
            { type: "takeCartridgeSave" },
            { type: "startRecording" },
            { type: "checkReplay", bytes: new Uint8Array([4]), checkpoint: null, keep: false },
            { type: "loadReplay", bytes: new Uint8Array([4]), checkpoint: 2, keep: true },
            { type: "stopRun" },
            { type: "clearRun" },
            { type: "debug", method: "debugger_add_breakpoint", args: [0, "8000"] },
            { type: "lcdFilter", starting: true, on: false },
            { type: "cyclePalette" },
            { type: "palettes" },
            { type: "paletteTo", name: "Palette: A" },
            { type: "colorChoices" },
            { type: "setColorCorrection", on: true },
            { type: "setOriginalGamesOnColor", on: false },
            { type: "setN64JoinHalves", on: false },
        ];
        const inputs: HostInput[] = [
            { type: "call", method: "set_button", args: [1, 2, true] },
            { type: "snesPadButton", port: 1, legacyButton: 0, pressed: true, nesFallback: null },
        ];
        for (const message of [...requests, ...inputs]) expect(structuredClone(message)).toEqual(message);
    });

    it("and so are its answers", async () => {
        const { host } = hostWith({ nes: fakeCore({ is_autorun_active: true, autorun_frame_index: 3 }) });
        const facts = await host.request({ type: "create", kind: "nes", options: {} });
        expect(facts.run.frameIndex).toBe(3);
        const delivery = await host.request({ type: "runFrame", watchStops: false });
        expect(structuredClone(facts)).toEqual(facts);
        expect(structuredClone(delivery)).toEqual(delivery);
    });
});

describe("the debugger through the host", () => {
    it("calls the core's debugger method with its arguments and answers with what it returned", async () => {
        const gba = fakeCore({ debugger_add_breakpoint: true, debugger_snapshot_json: '{"heading":"x"}' });
        const { host } = hostWith({ gba });
        await host.request({ type: "create", kind: "gba", options: {} });
        expect(await host.request({ type: "debug", method: "debugger_add_breakpoint", args: [1, "0800"] })).toBe(true);
        expect(await host.request({ type: "debug", method: "debugger_snapshot_json", args: [] })).toBe('{"heading":"x"}');
        expect(gba.calls).toContain("debugger_add_breakpoint(1,0800)");
    });

    it("answers a call that returns nothing with null, so the answer can be posted", async () => {
        const { host } = hostWith({ nes: fakeCore() });
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(await host.request({ type: "debug", method: "debugger_step_into", args: [] })).toBeNull();
    });

    it("refuses a method that is not the debugger's", async () => {
        const nes = fakeCore();
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        const request = { type: "debug", method: "load_state_bytes", args: [] } as unknown as HostRequest;
        await expect(host.request(request)).rejects.toThrow(/debugger/);
        expect(nes.calls).not.toContain("load_state_bytes()");
    });

    it("carries whether the debugger holds the game, the NES PPU viewer is open and the SNES IRQ timer is off in its facts", async () => {
        let open = false;
        const snes = fakeCore({
            is_debugger_open: () => open,
            debugger_open: () => {
                open = true;
            },
            debugger_irq_timer_off: true,
        });
        const { host } = hostWith({ snes });
        const facts = await host.request({ type: "create", kind: "snes", options: {} });
        expect(facts.debugger).toEqual({ open: false, ppuViewerOpen: false, irqTimerOff: true });
        await host.request({ type: "debug", method: "debugger_open", args: [] });
        expect(host.facts()?.debugger.open).toBe(true);
    });

    it("has no debugger facts set on a core without a debugger", async () => {
        const n64 = fakeCore({ is_debugger_open: undefined, debugger_is_ppu_viewer_open: undefined, debugger_irq_timer_off: undefined });
        const { host } = hostWith({ n64 });
        const facts = await host.request({ type: "create", kind: "n64", options: {} });
        expect(facts.debugger).toEqual({ open: false, ppuViewerOpen: false, irqTimerOff: false });
    });

    it("is a core-shaped object whose every call is a debug message", async () => {
        const requests: HostRequest[] = [];
        const debug = hostDebugger<{ debugger_watch_add(address: string, bits: number): boolean }>({
            request: (request) => {
                requests.push(request);
                return Promise.resolve(true as never);
            },
            generation: () => 1,
        });
        expect(await debug.debugger_watch_add("0200", 8)).toBe(true);
        expect(requests).toEqual([{ type: "debug", method: "debugger_watch_add", args: ["0200", 8] }]);
    });
});

describe("the picture settings through the host (nr-99pa.9.6)", () => {
    /** A core whose palettes are `names`, stepped by `cycle_palette` as F8 steps them. */
    function paletteCore(names: string[], extra: Record<string, unknown> = {}) {
        let at = 0;
        return fakeCore({
            palette_label: () => names[at],
            cycle_palette: () => {
                at = (at + 1) % names.length;
                return names[at];
            },
            ...extra,
        });
    }

    it("carries the palette, the colours and whether a Game Boy game is an original one in its facts", async () => {
        const gb = paletteCore(["Palette: DMG Green"], { color_label: "Colors: Raw", cgb_color_correction: true, is_original_game: true });
        const { host } = hostWith({ gb });
        const facts = await host.request({ type: "create", kind: "gb", options: {} });
        expect(facts.picture).toEqual({ paletteLabel: "Palette: DMG Green", colorLabel: "Colors: Raw", colorCorrection: true, isOriginalGame: true });
    });

    it("reads the Game Boy Advance's own colour correction, and no palette", async () => {
        const gba = fakeCore({ color_label: "Colors: LCD", color_correction: true, palette_label: "never asked" });
        const { host } = hostWith({ gba });
        const facts = await host.request({ type: "create", kind: "gba", options: {} });
        expect(facts.picture).toEqual({ paletteLabel: "", colorLabel: "Colors: LCD", colorCorrection: true, isOriginalGame: false });
        expect(gba.calls).not.toContain("palette_label()");
    });

    it("has no picture settings on a console without them", async () => {
        const { host } = hostWith({ snes: fakeCore() });
        const facts = await host.request({ type: "create", kind: "snes", options: {} });
        expect(facts.picture).toEqual({ paletteLabel: "", colorLabel: "", colorCorrection: false, isOriginalGame: false });
    });

    it("lists the palettes and leaves the one in use", async () => {
        const nes = paletteCore(["Palette: A", "Palette: B", "Palette: C"]);
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(await host.request({ type: "palettes" })).toEqual(["Palette: A", "Palette: B", "Palette: C"]);
        expect(host.facts()?.picture.paletteLabel).toBe("Palette: A");
    });

    it("steps to a named palette, and says when there is none by that name", async () => {
        const nes = paletteCore(["Palette: A", "Palette: B", "Palette: C"]);
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(await host.request({ type: "paletteTo", name: "Palette: C" })).toBe(true);
        expect(host.facts()?.picture.paletteLabel).toBe("Palette: C");
        expect(await host.request({ type: "paletteTo", name: "Palette: Z" })).toBe(false);
        expect(host.facts()?.picture.paletteLabel).toBe("Palette: C");
    });

    it("answers F8 with the core's corner message and the facts after it", async () => {
        const nes = paletteCore(["Palette: A", "Palette: B"]);
        const { host } = hostWith({ nes });
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(await host.request({ type: "cyclePalette" })).toBe("Palette: B");
        expect(host.facts()?.picture.paletteLabel).toBe("Palette: B");
    });

    it("lists the colour correction off and on in the core's words, leaving it as it was", async () => {
        for (const [kind, getter, setter] of [
            ["gb", "cgb_color_correction", "set_cgb_color_correction"],
            ["gba", "color_correction", "set_color_correction"],
        ] as const) {
            let on = true;
            const core = fakeCore({
                [getter]: () => on,
                [setter]: (value: boolean) => {
                    on = value;
                },
                color_label: () => (on ? "Colors: LCD" : "Colors: Raw"),
            });
            const { host } = hostWith({ [kind]: core });
            await host.request({ type: "create", kind, options: {} });
            expect(await host.request({ type: "colorChoices" })).toEqual({ labels: ["Colors: Raw", "Colors: LCD"], on: true });
            expect(on).toBe(true);
            const facts = await host.request({ type: "setColorCorrection", on: false });
            expect(on).toBe(false);
            expect(facts.picture).toMatchObject({ colorLabel: "Colors: Raw", colorCorrection: false });
        }
    });

    it("has no colour choices on a console without colour correction", async () => {
        const { host } = hostWith({ nes: fakeCore() });
        await host.request({ type: "create", kind: "nes", options: {} });
        expect(await host.request({ type: "colorChoices" })).toEqual({ labels: [], on: false });
    });

    it("starts or switches the Game Boy LCD filter and answers its palette", async () => {
        const gb = fakeCore({ lcd_filter_palette_rgba: new Uint8Array([7, 7, 7, 255]) });
        const { host } = hostWith({ gb });
        await host.request({ type: "create", kind: "gb", options: {} });
        expect([...(await host.request({ type: "lcdFilter", starting: true, on: true }))]).toEqual([7, 7, 7, 255]);
        await host.request({ type: "lcdFilter", starting: false, on: false });
        expect(gb.calls).toContain("start_lcd_filter(true)");
        expect(gb.calls).toContain("set_lcd_filter_active(false)");
    });

    it("tells a Game Boy which console original games run on", async () => {
        const gb = fakeCore();
        const { host } = hostWith({ gb });
        await host.request({ type: "create", kind: "gb", options: {} });
        await host.request({ type: "setOriginalGamesOnColor", on: true });
        expect(gb.calls).toContain("set_original_games_on_color(true)");
    });

    it("tells a Nintendo 64 whether to join picture halves, when Settings closes (nr-w1pc)", async () => {
        const n64 = fakeCore();
        const { host } = hostWith({ n64 });
        await host.request({ type: "create", kind: "n64", options: {} });
        await host.request({ type: "setN64JoinHalves", on: false });
        expect(n64.calls).toContain("set_join_halves(false)");
    });
});

describe("a debugger bound to its core (nr-99pa.9.6)", () => {
    type Snap = { debugger_snapshot_json(): string };
    /** Lets every answer on its way arrive. */
    const settle = async () => {
        for (let turn = 0; turn < 20; turn++) await Promise.resolve();
    };
    /** Whether `promise` has settled by now, and how. */
    function watch<T>(promise: Promise<T>) {
        const seen = { settled: false, value: undefined as T | undefined, error: undefined as unknown };
        promise.then(
            (value) => Object.assign(seen, { settled: true, value }),
            (error: unknown) => Object.assign(seen, { settled: true, error }),
        );
        return seen;
    }

    it("answers while its core is the host's", async () => {
        const { host } = hostWith({ nes: fakeCore({ debugger_snapshot_json: "{}" }) });
        await host.request({ type: "create", kind: "nes", options: {} });
        const debug = hostDebugger<Snap>(host);
        expect(await debug.debugger_snapshot_json()).toBe("{}");
    });

    it("never answers a call whose answer comes after another game started, so the old console's panel is never drawn", async () => {
        let answer: (value: string) => void = () => {};
        let generation = 1;
        const debug = hostDebugger<Snap>({
            request: () => new Promise((resolve) => (answer = resolve as (value: string) => void)) as never,
            generation: () => generation,
        });
        const seen = watch(debug.debugger_snapshot_json());
        generation = 2;
        answer("{}");
        await settle();
        expect(seen.settled).toBe(false);
    });

    it("never fails either, so a drawing abandoned with its game leaves nothing uncaught", async () => {
        let fail: (error: unknown) => void = () => {};
        let generation = 1;
        const debug = hostDebugger<Snap>({
            request: () => new Promise((_resolve, reject) => (fail = reject)) as never,
            generation: () => generation,
        });
        const seen = watch(debug.debugger_snapshot_json());
        generation = 2;
        fail(new Error("unreachable"));
        await settle();
        expect(seen.settled).toBe(false);
    });

    it("asks nothing of the host once another game started", async () => {
        const gb = fakeCore();
        const { host } = hostWith({ nes: fakeCore(), gb });
        await host.request({ type: "create", kind: "nes", options: {} });
        const debug = hostDebugger<Snap>(host);
        await host.request({ type: "create", kind: "gb", options: {} });
        const seen = watch(debug.debugger_snapshot_json());
        await settle();
        expect(seen.settled).toBe(false);
        expect(gb.calls).not.toContain("debugger_snapshot_json()");
    });

    it("passes on its own core's error", async () => {
        const { host } = hostWith({
            nes: fakeCore({
                debugger_snapshot_json: () => {
                    throw new Error("no snapshot");
                },
            }),
        });
        await host.request({ type: "create", kind: "nes", options: {} });
        await expect(hostDebugger<Snap>(host).debugger_snapshot_json()).rejects.toThrow("no snapshot");
    });
});
