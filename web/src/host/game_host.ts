/**
 * The game host (nr-99pa.9.1): the one way the page plays a game. Every call is a message, so the
 * host can later run the core in a Web Worker (nr-99pa.9, part 6) without the page changing:
 * a request is answered by a promise, input is posted and applied in order, and each frame comes
 * back whole with the sound made during it. Nothing here touches wasm; `in_page_host.ts` is the
 * backend that runs the core on the page's main thread.
 *
 * Save states and the cartridge save go through it too (nr-99pa.9.2), and so do recording and
 * replaying a run (nr-99pa.9.3), whose counters ride in the facts, and every console's debugger
 * panel (nr-99pa.9.4), whose whether-held answers ride in them too, and the game's side of
 * playing together (nr-99pa.9.5): the frame run on both pads, its state hash, resets and the resync
 * states. The lockstep rules themselves hold no game and stay with the page.
 */
import type { ConsoleKind } from "../console/consoles";
import type { KeyBindingRow } from "../input/key_bindings";

/** The run the core records or replays, as of the host's last reply or input. */
export interface RunFacts {
    /** A run is armed: recording or replaying. */
    active: boolean;
    /** The run records: a recording, or a Keep-recording replay. */
    recording: boolean;
    /** The run's own input plays: a pure replay, or a Keep-recording one still in its recorded part. */
    replaying: boolean;
    /** A pure replay has played every recorded frame. */
    finished: boolean;
    /** Frames played or recorded so far. */
    frameIndex: number;
    /** The run's length in frames. */
    totalFrames: number;
    /** Checkpoints whose picture did not match the recording. */
    crcMismatches: number;
    /** Checkpoints compared with the recording so far. */
    checkpointsVerified: number;
}

/** The debugger's answers the page needs at once, as of the host's last reply or input. */
export interface DebuggerFacts {
    /** The debugger holds the game. */
    open: boolean;
    /** The NES panel's PPU viewer is open. */
    ppuViewerOpen: boolean;
    /** The SNES game has its IRQ timer off, so a Run to IRQ can never arrive. */
    irqTimerOff: boolean;
}

/** The picture settings' answers the page shows at once: empty or false where a console has none. */
export interface PictureFacts {
    /** The palette in use, in the Palette button's words (the NES and Game Boy); else "". */
    paletteLabel: string;
    /** The colour correction in the Colors button's words (the Game Boy and GBA); else "". */
    colorLabel: string;
    /** The colour correction is on (the Game Boy and GBA). */
    colorCorrection: boolean;
    /** A Game Boy game made for the original Game Boy. */
    isOriginalGame: boolean;
}

/** What the page may read at once: the core's answers as of the host's last reply or input. */
export interface CoreFacts {
    kind: ConsoleKind;
    frameRateHz: number;
    /** The console's own picture size. */
    screenWidth: number;
    screenHeight: number;
    /** The size of the frame drawn last, where it can change from frame to frame (the SNES); else null. */
    frameWidth: number | null;
    frameHeight: number | null;
    /** A Game Boy game running on the Game Boy Color; false on every other console. */
    isColor: boolean;
    /** The run the core records or replays; nothing active on a core without runs. */
    run: RunFacts;
    /** The core's answers to its device questions, keyed `method(port)` or `method()`. */
    devices: Record<string, boolean>;
    /** The debugger's answers; all false on a core without a debugger. */
    debugger: DebuggerFacts;
    /** The picture settings' answers (nr-99pa.9.6). */
    picture: PictureFacts;
}

export interface PlaybackAudio {
    channels: number;
    samples: Float32Array;
}

/** One frame: its picture, the sound made while it ran, and the facts after it. */
export interface FrameDelivery {
    frame: Uint8Array;
    audio: PlaybackAudio;
    /** The debugger stopped the game during this frame: the picture is where it stopped. */
    stopped: boolean;
    facts: CoreFacts;
}

/** How a new core starts: the colour choices a Game Boy or GBA game is made with, and the N64 picture's. */
export interface CreateOptions {
    cgbColorCorrection?: boolean;
    originalGamesOnColor?: boolean;
    gbaColorCorrection?: boolean;
    skipGbaBiosIntro?: boolean;
    /** Whether a sharp N64 picture drawn in two halves is joined (nr-w1pc); joined when absent. */
    n64JoinHalves?: boolean;
}

/** A load's outcome: the core's own error (a refusal is a string) or null, and the notes it made. */
export interface LoadResult {
    error: unknown;
    toasts: unknown[];
    facts: CoreFacts | null;
}

export type HostRequest =
    | { type: "create"; kind: ConsoleKind; options: CreateOptions }
    | { type: "load"; rom: Uint8Array; name: string; firmware: { chip: string; image: Uint8Array } | null }
    /** Tries a file on a core of its own: its firmware first, then the file, then the moment `state` it is to start from. */
    | {
          type: "tryLoad";
          kind: ConsoleKind;
          rom: Uint8Array;
          name: string;
          firmware?: { chip: string; image: Uint8Array } | null;
          state?: Uint8Array;
      }
    | { type: "runFrame"; watchStops: boolean }
    /** Playing together: one frame of the shared game on both pads, its state hashed after it when `hash`. */
    | { type: "playFrame"; pad1: number; pad2: number; hash: boolean }
    | { type: "takeAudio" }
    | { type: "reset"; soft: boolean }
    | { type: "setMuted"; muted: boolean }
    | { type: "setAudioSampleRate"; rate: number }
    | { type: "keys"; rows: KeyBindingRow[]; ports: number[]; pressed: boolean; repeat: boolean; debuggerHeld: boolean }
    | { type: "drop" }
    /** The facts as they are now, after something reached the core through the escape hatch. */
    | { type: "facts" }
    | { type: "saveState" }
    | { type: "loadState"; bytes: Uint8Array }
    /** Puts a kept cartridge save back; rejects when it does not fit the game. */
    | { type: "restoreCartridgeSave"; bytes: Uint8Array }
    /** The cartridge save when the game changed it since last taken; else null. */
    | { type: "takeCartridgeSave" }
    /** Arms a recording: every frame from now on is recorded. */
    | { type: "startRecording" }
    /** Whether `bytes` is a run this console can replay from `checkpoint` (power-on when null); arms nothing, rejects with the core's refusal. */
    | { type: "checkReplay"; bytes: Uint8Array; checkpoint: number | null; keep: boolean }
    /** Arms a replay, restoring its checkpoint's state; rejects with the core's error. */
    | { type: "loadReplay"; bytes: Uint8Array; checkpoint: number | null; keep: boolean }
    /** Ends the run: a recording's file, empty for a replay or no run. */
    | { type: "stopRun" }
    /** Ends the run with nothing kept. */
    | { type: "clearRun" }
    /** One of the debugger panel's calls on the core; answered with what it returned. */
    | { type: "debug"; method: DebugMethod; args: DebugArg[] }
    /** The Game Boy LCD filter starts with a game (its starting palette) or is switched; answers its palette as RGBA. */
    | { type: "lcdFilter"; starting: boolean; on: boolean }
    /** F8: the running core decides what it changes; answers its corner message, "" when nothing changed. */
    | { type: "cyclePalette" }
    /** The palettes F8 steps through, from the one in use, which stays in use. */
    | { type: "palettes" }
    /** Steps to the palette named `name`; false, back where it began, when there is none. */
    | { type: "paletteTo"; name: string }
    /** The Colours list: the correction off and on in the core's words, and whether it is on. */
    | { type: "colorChoices" }
    /** Turns the colour correction on or off (the Game Boy and GBA). */
    | { type: "setColorCorrection"; on: boolean }
    /** "Game Boy games run on": the Color when `on`. */
    | { type: "setOriginalGamesOnColor"; on: boolean }
    /** "Join picture halves" (nr-w1pc): whether a Nintendo 64 joins a picture drawn in two halves. */
    | { type: "setN64JoinHalves"; on: boolean };

export interface HostReplies {
    create: CoreFacts;
    load: LoadResult;
    tryLoad: { error: unknown };
    runFrame: FrameDelivery;
    /** The frame's picture, the host's own copy, and the hash of the state after it when asked. */
    playFrame: { frame: Uint8Array; hash: number | null };
    takeAudio: PlaybackAudio;
    reset: CoreFacts;
    setMuted: void;
    setAudioSampleRate: boolean;
    /** A key flipped a Super Scope's Turbo: which way it is now, else null. */
    keys: { turbo: boolean | null };
    drop: void;
    facts: CoreFacts | null;
    saveState: Uint8Array;
    loadState: CoreFacts;
    restoreCartridgeSave: void;
    takeCartridgeSave: Uint8Array | null;
    startRecording: CoreFacts;
    checkReplay: void;
    loadReplay: CoreFacts;
    stopRun: Uint8Array;
    clearRun: CoreFacts;
    debug: DebugValue;
    lcdFilter: Uint8Array;
    cyclePalette: string;
    palettes: string[];
    paletteTo: boolean;
    colorChoices: { labels: string[]; on: boolean };
    setColorCorrection: CoreFacts;
    setOriginalGamesOnColor: void;
    setN64JoinHalves: void;
}

export type ReplyTo<R extends HostRequest> = HostReplies[R["type"]];

/** The core setters input may call, by name. */
export const INPUT_METHODS = [
    "set_button",
    "set_stick",
    "insert_vs_coin",
    "set_mouse_x_position",
    "set_mouse_y_position",
    "set_mouse_left_button",
    "set_mouse_right_button",
    "add_mouse_motion",
    "set_superscope_position",
    "set_superscope_trigger",
    "set_superscope_cursor",
    "set_superscope_turbo",
    "set_superscope_pause",
] as const;

export type InputMethod = (typeof INPUT_METHODS)[number];

/** The core's debugger calls the panels may make, by name: every console's, the NES's through the SNES's. */
export const DEBUG_METHODS = [
    "is_debugger_open",
    "debugger_open",
    "debugger_continue",
    "debugger_step_over",
    "debugger_step_into",
    "debugger_snapshot_json",
    "debugger_disasm_json",
    // Run to
    "debugger_run_to",
    "debugger_run_to_next_frame",
    "debugger_run_to_next_scanline",
    "debugger_run_to_nmi",
    "debugger_run_to_irq",
    "debugger_run_to_interrupt",
    // Breakpoints
    "debugger_add_breakpoint",
    "debugger_remove_breakpoint",
    "debugger_set_breakpoint_enabled",
    "debugger_breakpoint_add",
    "debugger_breakpoint_remove",
    "debugger_breakpoint_set_enabled",
    // Memory and the hexdump
    "debugger_memory",
    "debugger_memory_go",
    "debugger_memory_nudge",
    "debugger_memory_pick_region",
    "debugger_hexdump_prev_16",
    "debugger_hexdump_next_16",
    "debugger_hexdump_set_base",
    // Memory Watch
    "debugger_watch_add",
    "debugger_watch_update",
    "debugger_watch_set_size",
    "debugger_watch_remove",
    // What a game keeps in the browser
    "debugger_saved_text",
    "debugger_restore_text",
    "debugger_saved_breakpoints",
    "debugger_saved_watches",
    "debugger_restore",
    // The SNES's SPC700 view and its IRQ timer
    "debugger_show_spc700",
    "debugger_irq_timer_off",
    // PPU viewers
    "debugger_is_ppu_viewer_open",
    "debugger_toggle_ppu_viewer",
    "debugger_ppu_pattern_tables_rgba",
    "debugger_ppu_nametables_rgba",
    "debugger_ppu_scroll_json",
    "debugger_ppu_info_json",
    "debugger_ppu_json",
    "debugger_ppu_tiles_rgba",
    "debugger_ppu_tile_readout",
    "debugger_ppu_map_rgba",
    "debugger_ppu_layer_rgba",
    "debugger_ppu_sprite_rgba",
    "debugger_ppu_sprites_rgba",
    "debugger_ppu_screen_rgba",
    "debugger_ppu_colour_readout",
] as const;

export type DebugMethod = (typeof DEBUG_METHODS)[number];
export type DebugArg = number | string | boolean;
/** What a debugger call returns; a call that returns nothing answers null. */
export type DebugValue = string | number | boolean | Uint8Array | null;

export type HostInput =
    | { type: "call"; method: InputMethod; args: Array<number | boolean> }
    /** A pad's SNES button: an SNES pad in an NES port, the SNES's own, else `nesFallback` as a plain button. */
    | { type: "snesPadButton"; port: number; legacyButton: number; pressed: boolean; nesFallback: number | null };

/** The device questions the host answers, with the ports each is asked for. */
export const DEVICE_QUESTIONS: ReadonlyArray<readonly [string, ReadonlyArray<number | null>]> = [
    ["is_zapper_active", [1, 2]],
    ["is_snes_mouse_active", [1, 2]],
    ["is_mouse_emulated_controller", [1, 2]],
    ["has_expansion_mouse_controller", [null]],
    ["is_four_score_enabled", [null]],
    ["has_mouse", [null]],
    ["has_mouse_on_port", [1, 2]],
    ["has_superscope", [null]],
    ["has_superscope_on_port", [1, 2]],
    ["is_multitap_on_port", [1, 2]],
];

export function deviceKey(method: string, port: number | null): string {
    return port === null ? `${method}()` : `${method}(${port})`;
}

export interface ActiveCore<Inst = unknown> {
    kind: ConsoleKind;
    inst: Inst;
}

export interface GameHost<Inst = unknown> {
    /** Asks the core something; answered in the order asked, after every input posted before it. */
    request<R extends HostRequest>(request: R): Promise<ReplyTo<R>>;
    /** Input for the core, applied in the order posted. */
    post(input: HostInput): void;
    /** The facts as of the last reply or input; null with no core. */
    facts(): CoreFacts | null;
    /** Which core the page's calls go to: changes whenever a core is created or dropped. */
    generation(): number;
}

/** The core's input surface as the input helpers see it: questions from the facts, setters as messages. */
export interface InputCore {
    is_zapper_active(port: number): boolean;
    is_snes_mouse_active(port: number): boolean;
    is_mouse_emulated_controller(port: number): boolean;
    has_expansion_mouse_controller(): boolean;
    is_four_score_enabled(): boolean;
    has_mouse(): boolean;
    has_mouse_on_port(port: number): boolean;
    has_superscope(): boolean;
    has_superscope_on_port(port: number): boolean;
    is_multitap_on_port(port: number): boolean;
    set_button(controller: number, button: number, pressed: boolean): void;
    set_stick(x: number, y: number): void;
    set_mouse_x_position(position: number): void;
    set_mouse_y_position(position: number): void;
    /** The NES's mouse buttons take `pressed`; the SNES Mouse's take its port first. */
    set_mouse_left_button(...args: [boolean] | [number, boolean]): void;
    set_mouse_right_button(...args: [boolean] | [number, boolean]): void;
    add_mouse_motion(dx: number, dy: number, width: number, height: number): void;
    set_superscope_position(port: number, x: number, y: number): void;
    set_superscope_trigger(port: number, pressed: boolean): void;
    set_superscope_cursor(port: number, pressed: boolean): void;
    set_superscope_turbo(port: number, pressed: boolean): void;
    set_superscope_pause(port: number, pressed: boolean): void;
}

/** The host's input as a core-shaped object, so the existing input helpers drive it unchanged. */
export function inputCore(host: Pick<GameHost, "facts" | "post">): InputCore {
    const ask = (method: string) => (port?: number) => host.facts()?.devices[deviceKey(method, port ?? null)] ?? false;
    const call = (method: InputMethod) => (...args: Array<number | boolean>) => host.post({ type: "call", method, args });
    const questions = Object.fromEntries(DEVICE_QUESTIONS.map(([method]) => [method, ask(method)]));
    const setters = Object.fromEntries(INPUT_METHODS.map((method) => [method, call(method)]));
    return { ...questions, ...setters } as unknown as InputCore;
}

/**
 * A core's debugger surface `C`, as the host offers it: the same calls, each one a `debug` message
 * answered by a promise.
 */
export type HostDebugger<C> = {
    [K in keyof C]: C[K] extends (...args: infer A) => infer R ? (...args: A) => Promise<R> : never;
};

/** A promise that never settles: the answer to a call meant for a core that is gone. */
const NEVER: Promise<never> = new Promise<never>(() => {});

/**
 * The host's debugger as a core-shaped object, so a panel calls it as it called the core. It is
 * bound to the core running when it is made (nr-99pa.9.6): a call made, or answered, once another
 * core took its place never settles, so a drawing still waiting when the game changes stops there
 * and never draws the old console's panel, and nothing is left uncaught.
 */
export function hostDebugger<C>(host: Pick<GameHost, "request" | "generation">): HostDebugger<C> {
    const made = host.generation();
    const live = () => host.generation() === made;
    const call =
        (method: DebugMethod) =>
        (...args: DebugArg[]): Promise<DebugValue> => {
            if (!live()) return NEVER;
            return host.request({ type: "debug", method, args }).then(
                (value) => (live() ? value : NEVER),
                (error: unknown) => (live() ? Promise.reject(error) : NEVER),
            );
        };
    return Object.fromEntries(DEBUG_METHODS.map((method) => [method, call(method)])) as unknown as HostDebugger<C>;
}

/** The host as the save-state controller's runtime: the core's whole state, by message. */
export function hostSaveState(host: Pick<GameHost, "request">) {
    return {
        save_state_bytes: () => host.request({ type: "saveState" }),
        load_state_bytes: (bytes: Uint8Array) => host.request({ type: "loadState", bytes }),
    };
}

/** The host as the cartridge-save keeper's core: the game's own save, by message. */
export function hostCartridgeSave(host: Pick<GameHost, "request">) {
    return {
        restore_cartridge_save: (bytes: Uint8Array) => host.request({ type: "restoreCartridgeSave", bytes }),
        take_changed_cartridge_save: () => host.request({ type: "takeCartridgeSave" }),
    };
}
