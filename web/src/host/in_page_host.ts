/**
 * The game host's in-page backend (nr-99pa.9.1): it answers every message against a core on the
 * page's main thread, at once and in order, so playing is exactly as it was before the host. The
 * console-specific input rules live here because a backend in a worker cannot ask the page what
 * the core says.
 */
import type { ConsoleKind } from "../console/consoles";
import { getPlaybackAudioSamples } from "../audio/playback_samples";
import { configureEmulatorAudioSampleRate } from "../audio/audio_output_rate";
import { applyKeyBindings, type KeyBindingSink } from "../input/key_bindings";
import { applyJoypadButtonIfAllowed } from "../input/mouse_input";
import { ownedFrame } from "../netplay/owned_frame";
import { remapLegacySnesButtonId } from "../input/snes_button_mapping";
import { shouldSuppressSnesJoypadInput } from "../input/snes_input";
import { cyclePaletteTo, listPalettes, type PaletteCycler } from "../display/palette_button";
import {
    DEBUG_METHODS,
    DEVICE_QUESTIONS,
    INPUT_METHODS,
    deviceKey,
    type ActiveCore,
    type CoreFacts,
    type CreateOptions,
    type DebuggerFacts,
    type GameHost,
    type HostInput,
    type HostReplies,
    type HostRequest,
    type PictureFacts,
    type ReplyTo,
    type RunFacts,
} from "./game_host";

/** What the backend calls on a core; a console without a call simply lacks it. */
export interface HostCore {
    load_rom(rom: Uint8Array, name: string): void;
    free(): void;
    frame_rate_hz(): number;
    screen_width(): number;
    screen_height(): number;
    set_audio_muted(muted: boolean): void;
    get_audio_samples(): Float32Array;
    get_audio_samples_stereo?(): Float32Array;
    set_audio_sample_rate?(rate: number): void;
    render_frame_rgba?(): Uint8Array;
    render_frame_rgb?(): Uint8Array;
    frame_width?(): number;
    frame_height?(): number;
    reset?(soft: boolean): void;
    drain_toasts?(): unknown[];
    debugger_take_stop?(): boolean;
    /** The whole game state as one number, the same on two games that are the same (playing together). */
    state_hash?(): number;
    set_dsp_firmware?(chip: string, image: Uint8Array): void;
    set_button(controller: number, button: number, pressed: boolean): void;
    set_snes_button?(controller: number, button: number, pressed: boolean): boolean;
    insert_vs_coin?(slot: number): void;
    has_superscope_on_port?(port: number): boolean;
    set_superscope_pause?(port: number, pressed: boolean): void;
    toggle_superscope_turbo?(port: number): boolean | undefined;
    is_color?(): boolean;
    save_state_bytes?(): Uint8Array;
    load_state_bytes?(bytes: Uint8Array): void;
    restore_cartridge_save?(bytes: Uint8Array): void;
    take_changed_cartridge_save?(): Uint8Array | undefined;
    start_autorun_recording?(): void;
    check_autorun_playback?(bytes: Uint8Array, checkpoint: number, keep: boolean): void;
    load_autorun_playback?(bytes: Uint8Array, checkpoint: number, keep: boolean): void;
    stop_autorun?(): Uint8Array;
    clear_autorun?(): void;
    is_autorun_active?(): boolean;
    autorun_is_recording?(): boolean;
    autorun_is_replaying?(): boolean;
    autorun_playback_finished?(): boolean;
    autorun_frame_index?(): number;
    autorun_total_frames?(): number;
    autorun_crc_mismatches?(): number;
    autorun_checkpoints_verified?(): number;
    is_debugger_open?(): boolean;
    debugger_is_ppu_viewer_open?(): boolean;
    debugger_irq_timer_off?(): boolean;
    palette_label?(): string;
    cycle_palette?(): string;
    color_label?(): string;
    cgb_color_correction?(): boolean;
    set_cgb_color_correction?(on: boolean): void;
    color_correction?(): boolean;
    set_color_correction?(on: boolean): void;
    is_original_game?(): boolean;
    set_original_games_on_color?(on: boolean): void;
    set_join_halves?(on: boolean): void;
    start_lcd_filter?(on: boolean): void;
    set_lcd_filter_active?(on: boolean): void;
    lcd_filter_palette_rgba?(): Uint8Array;
}

/** Makes a core of `kind` as `options` say; in a worker this is the only place wasm is touched. */
export type CoreFactory<Inst extends HostCore> = (kind: ConsoleKind, options: CreateOptions) => Inst;

/** The core's methods by name, for the calls and questions the host forwards. */
type Callable = Record<string, ((...args: unknown[]) => unknown) | undefined>;

export function createInPageHost<Inst extends HostCore>(makeCore: CoreFactory<Inst>): GameHost<Inst> {
    let active: ActiveCore<Inst> | null = null;
    let facts: CoreFacts | null = null;
    let generation = 0;

    function readRun(inst: HostCore): RunFacts {
        return {
            active: Boolean(inst.is_autorun_active?.()),
            recording: Boolean(inst.autorun_is_recording?.()),
            replaying: Boolean(inst.autorun_is_replaying?.()),
            finished: Boolean(inst.autorun_playback_finished?.()),
            frameIndex: Number(inst.autorun_frame_index?.() ?? 0),
            totalFrames: Number(inst.autorun_total_frames?.() ?? 0),
            crcMismatches: Number(inst.autorun_crc_mismatches?.() ?? 0),
            checkpointsVerified: Number(inst.autorun_checkpoints_verified?.() ?? 0),
        };
    }

    function readDebugger(inst: HostCore): DebuggerFacts {
        return {
            open: Boolean(inst.is_debugger_open?.()),
            ppuViewerOpen: Boolean(inst.debugger_is_ppu_viewer_open?.()),
            irqTimerOff: Boolean(inst.debugger_irq_timer_off?.()),
        };
    }

    function readPicture(core: ActiveCore<Inst>): PictureFacts {
        const { kind, inst } = core;
        const palettes = kind === "nes" || kind === "gb";
        const colors = kind === "gb" || kind === "gba";
        return {
            paletteLabel: palettes ? String(inst.palette_label?.() ?? "") : "",
            colorLabel: colors ? String(inst.color_label?.() ?? "") : "",
            colorCorrection: Boolean(kind === "gb" ? inst.cgb_color_correction?.() : kind === "gba" ? inst.color_correction?.() : false),
            isOriginalGame: kind === "gb" && Boolean(inst.is_original_game?.()),
        };
    }

    /** Turns the running Game Boy's or GBA's colour correction on or off. */
    function setColorCorrection(core: ActiveCore<Inst>, on: boolean) {
        if (core.kind === "gb") core.inst.set_cgb_color_correction?.(on);
        else if (core.kind === "gba") core.inst.set_color_correction?.(on);
    }

    /** The running core's palettes, as a source that can only step to the next one; null where F8 cycles none. */
    function paletteSource(core: ActiveCore<Inst>): PaletteCycler | null {
        if (core.kind !== "nes" && core.kind !== "gb") return null;
        const inst = core.inst;
        return { label: () => String(inst.palette_label?.() ?? ""), cycle: () => void inst.cycle_palette?.() };
    }

    function readFacts(core: ActiveCore<Inst>): CoreFacts {
        const inst = core.inst as unknown as Callable;
        const devices: Record<string, boolean> = {};
        for (const [method, ports] of DEVICE_QUESTIONS) {
            const ask = inst[method];
            if (typeof ask !== "function") continue;
            for (const port of ports) {
                devices[deviceKey(method, port)] = Boolean(port === null ? ask.call(inst) : ask.call(inst, port));
            }
        }
        return {
            kind: core.kind,
            frameRateHz: core.inst.frame_rate_hz(),
            screenWidth: core.inst.screen_width(),
            screenHeight: core.inst.screen_height(),
            frameWidth: core.inst.frame_width?.() ?? null,
            frameHeight: core.inst.frame_height?.() ?? null,
            isColor: core.kind === "gb" && Boolean(core.inst.is_color?.()),
            run: readRun(core.inst),
            devices,
            debugger: readDebugger(core.inst),
            picture: readPicture(core),
        };
    }

    function refresh(): CoreFacts | null {
        facts = active ? readFacts(active) : null;
        return facts;
    }

    function free(inst: HostCore) {
        try {
            inst.free();
        } catch {
            // A core that panicked cannot be freed; it is simply dropped.
        }
    }

    function renderFrame(core: ActiveCore<Inst>): Uint8Array {
        const render = core.kind === "gba" ? core.inst.render_frame_rgb : core.inst.render_frame_rgba;
        return render!.call(core.inst);
    }

    function current(): ActiveCore<Inst> {
        if (!active) throw new Error("The game host has no core");
        return active;
    }

    /** Drains the core's notes, a console without them giving none. */
    function toasts(inst: HostCore): unknown[] {
        return typeof inst.drain_toasts === "function" ? inst.drain_toasts() : [];
    }

    /** A pad button on a console: an NES port a mouse-like controller holds, or an SNES port a scope or mouse holds, takes none. */
    function padButton(core: ActiveCore<Inst>, port: number, button: number, pressed: boolean) {
        if (core.kind === "nes") {
            applyJoypadButtonIfAllowed(core.inst as never, port, button, pressed);
        } else if (core.kind === "snes") {
            if (!shouldSuppressSnesJoypadInput(core.inst as never, port)) core.inst.set_button(port, button, pressed);
        } else {
            core.inst.set_button(port, button, pressed);
        }
    }

    function keySink(core: ActiveCore<Inst>, debuggerHeld: boolean, turbo: { on: boolean | null }): KeyBindingSink {
        const inst = core.inst;
        const pad = (port: number, button: number, pressed: boolean) => padButton(core, port, button, pressed);
        if (core.kind === "nes") {
            return {
                pad,
                snesPad: (port, button, pressed) => inst.set_snes_button?.(port, button, pressed) ?? false,
                // A coin's pulse made while the debugger holds the game would be seen later.
                vsCoin: () => {
                    if (!debuggerHeld) inst.insert_vs_coin?.(0);
                },
            };
        }
        if (core.kind === "snes") {
            return {
                pad,
                scope: (action, pressed, repeat) => {
                    const port = [1, 2].find((p) => inst.has_superscope_on_port?.(p)) ?? null;
                    if (port === null) return false;
                    if (action === "pause") {
                        inst.set_superscope_pause?.(port, pressed);
                    } else if (pressed && !repeat && !debuggerHeld) {
                        // The Turbo switch is flipped, not held: it waits for the game to run.
                        const on = inst.toggle_superscope_turbo?.(port);
                        if (on !== undefined) turbo.on = on;
                    }
                    return true;
                },
            };
        }
        return { pad };
    }

    function answer(request: HostRequest): HostReplies[HostRequest["type"]] {
        switch (request.type) {
            case "create": {
                generation++;
                if (active) free(active.inst);
                active = null;
                facts = null;
                active = { kind: request.kind, inst: makeCore(request.kind, request.options) };
                return refresh()!;
            }
            case "load": {
                const core = current();
                try {
                    if (request.firmware) core.inst.set_dsp_firmware?.(request.firmware.chip, request.firmware.image);
                    core.inst.load_rom(request.rom, request.name);
                    return { error: null, toasts: toasts(core.inst), facts: refresh() };
                } catch (error: unknown) {
                    // A core that panicked answers nothing more: its error is what is passed back.
                    try {
                        return { error, toasts: toasts(core.inst), facts: refresh() };
                    } catch {
                        return { error, toasts: [], facts: null };
                    }
                }
            }
            case "tryLoad": {
                let trial: Inst | null = null;
                try {
                    trial = makeCore(request.kind, { skipGbaBiosIntro: true });
                    if (request.firmware) trial.set_dsp_firmware?.(request.firmware.chip, request.firmware.image);
                    trial.load_rom(request.rom, request.name);
                    if (request.state) trial.load_state_bytes!(request.state);
                    return { error: null };
                } catch (error: unknown) {
                    return { error };
                } finally {
                    if (trial) free(trial);
                }
            }
            case "runFrame": {
                const core = current();
                let frame = renderFrame(core);
                let stopped = false;
                if (request.watchStops && core.inst.debugger_take_stop?.()) {
                    stopped = true;
                    // The held game does not run: this is the picture as it stopped.
                    frame = renderFrame(core);
                }
                const audio = getPlaybackAudioSamples(core.kind, core.inst);
                return { frame, audio, stopped, facts: refresh()! };
            }
            case "playFrame": {
                const core = current();
                const buttons = core.kind === "snes" ? 12 : 8;
                for (let button = 0; button < buttons; button++) {
                    core.inst.set_button(1, button, ((request.pad1 >> button) & 1) === 1);
                    core.inst.set_button(2, button, ((request.pad2 >> button) & 1) === 1);
                }
                // Hashing may grow wasm memory, which empties a view of it (nr-h83v).
                const frame = ownedFrame(renderFrame(core));
                const hash = request.hash ? (core.inst.state_hash?.() ?? 0) : null;
                return { frame, hash };
            }
            case "takeAudio": {
                // Playing together made the frame: its size is read again with its sound.
                const core = current();
                const audio = getPlaybackAudioSamples(core.kind, core.inst);
                refresh();
                return audio;
            }
            case "reset":
                current().inst.reset?.(request.soft);
                return refresh()!;
            case "setMuted":
                active?.inst.set_audio_muted(request.muted);
                return undefined;
            case "setAudioSampleRate":
                return active ? configureEmulatorAudioSampleRate(active.inst, request.rate) : false;
            case "keys": {
                const core = current();
                const turbo = { on: null as boolean | null };
                applyKeyBindings(request.rows, keySink(core, request.debuggerHeld, turbo), request.ports, { repeat: request.repeat }, request.pressed);
                refresh();
                return { turbo: turbo.on };
            }
            case "drop":
                generation++;
                active = null;
                facts = null;
                return undefined;
            case "facts":
                return refresh();
            case "saveState":
                return current().inst.save_state_bytes!();
            case "loadState":
                current().inst.load_state_bytes!(request.bytes);
                return refresh()!;
            case "restoreCartridgeSave":
                current().inst.restore_cartridge_save?.(request.bytes);
                return undefined;
            case "takeCartridgeSave":
                return current().inst.take_changed_cartridge_save?.() ?? null;
            case "startRecording":
                current().inst.start_autorun_recording?.();
                return refresh()!;
            case "checkReplay":
                // The core takes -1 for a replay from power-on.
                current().inst.check_autorun_playback?.(request.bytes, request.checkpoint ?? -1, request.keep);
                return undefined;
            case "loadReplay":
                current().inst.load_autorun_playback?.(request.bytes, request.checkpoint ?? -1, request.keep);
                return refresh()!;
            case "stopRun": {
                const bytes = current().inst.stop_autorun?.() ?? new Uint8Array(0);
                refresh();
                return bytes;
            }
            case "clearRun":
                current().inst.clear_autorun?.();
                return refresh()!;
            case "debug": {
                if (!(DEBUG_METHODS as readonly string[]).includes(request.method)) {
                    throw new Error(`${String(request.method)} is not one of the debugger's calls`);
                }
                const inst = current().inst as unknown as Callable;
                const value = inst[request.method]?.apply(inst, request.args);
                refresh();
                return (value ?? null) as HostReplies["debug"];
            }
            case "lcdFilter": {
                const core = current();
                if (core.kind !== "gb") return new Uint8Array(0);
                if (request.starting) core.inst.start_lcd_filter?.(request.on);
                else core.inst.set_lcd_filter_active?.(request.on);
                const palette = core.inst.lcd_filter_palette_rgba?.() ?? new Uint8Array(0);
                refresh();
                return palette;
            }
            case "cyclePalette": {
                const message = String(current().inst.cycle_palette?.() ?? "");
                refresh();
                return message;
            }
            case "palettes": {
                const source = paletteSource(current());
                return source ? listPalettes(source) : [];
            }
            case "paletteTo": {
                const source = paletteSource(current());
                const found = source ? cyclePaletteTo(source, request.name) : false;
                refresh();
                return found;
            }
            case "colorChoices": {
                const core = current();
                if (core.kind !== "gb" && core.kind !== "gba") return { labels: [], on: false };
                // The core names each setting only while it is in use: each is tried, then the one in use put back.
                const on = readPicture(core).colorCorrection;
                setColorCorrection(core, false);
                const off = String(core.inst.color_label?.() ?? "");
                setColorCorrection(core, true);
                const onLabel = String(core.inst.color_label?.() ?? "");
                setColorCorrection(core, on);
                return { labels: [off, onLabel], on };
            }
            case "setColorCorrection":
                setColorCorrection(current(), request.on);
                return refresh()!;
            case "setOriginalGamesOnColor": {
                const core = current();
                if (core.kind === "gb") core.inst.set_original_games_on_color?.(request.on);
                return undefined;
            }
            case "setN64JoinHalves": {
                const core = current();
                if (core.kind === "n64") core.inst.set_join_halves?.(request.on);
                return undefined;
            }
        }
    }

    function apply(input: HostInput) {
        const core = active;
        if (!core) return;
        if (input.type === "call") {
            if (!(INPUT_METHODS as readonly string[]).includes(input.method)) return;
            const inst = core.inst as unknown as Callable;
            inst[input.method]?.apply(inst, input.args);
        } else {
            const { port, legacyButton, pressed, nesFallback } = input;
            if (core.kind === "nes" && core.inst.set_snes_button?.(port, legacyButton, pressed)) {
                // An SNES pad in an NES port took it.
            } else if (core.kind === "snes") {
                // A pad's ids are the NES-side SNES pad's; the SNES core numbers its buttons its own way.
                padButton(core, port, remapLegacySnesButtonId(legacyButton), pressed);
            } else if (nesFallback !== null) {
                padButton(core, port, nesFallback, pressed);
            }
        }
        refresh();
    }

    return {
        request<R extends HostRequest>(request: R): Promise<ReplyTo<R>> {
            try {
                return Promise.resolve(answer(request) as ReplyTo<R>);
            } catch (error: unknown) {
                return Promise.reject(error);
            }
        },
        post: apply,
        facts: () => facts,
        generation: () => generation,
    };
}
