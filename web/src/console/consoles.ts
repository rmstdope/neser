/**
 * The one list of consoles the web frontend runs, and what the web layer does differently for each.
 *
 * Adding a console to the web is one row here plus its wasm binding (and that binding's arm of
 * `ActiveEmulator` in app.ts). Its ROM extensions are not here: they are a row in Rust's
 * `platform::rom_extensions`, which reaches the page through the binding. Nor are the keys its
 * players are shown: Rust renders them from `platform::key_bindings` (see player_keys.ts). Facts the
 * core reports at runtime — screen size, frame rate, the audio sample rate it is configured to —
 * stay with the binding and are not copied here.
 */

export const CONSOLE_KINDS = ["nes", "gb", "gba", "snes", "n64"] as const;

export type ConsoleKind = (typeof CONSOLE_KINDS)[number];

export interface ConsoleProfile {
    /** Pixel layout of the frame the binding hands to the display. */
    frameFormat: "rgb" | "rgba";
    audio: {
        /** Whether the binding's interleaved stereo samples are played when it offers them. */
        stereo: boolean;
        /** Which normalizer in audio/audio_normalizer.ts brings its samples into Web Audio's range. */
        sampleScale: "nes" | "gb" | "gba";
    };
    /** Which filters F4 cycles through: the NES set, the Game Boy set, or the Game Boy Advance set. */
    filterFamily: "nes" | "gb" | "gba";
    /** The filter a game of this console starts on when the current one does not apply. */
    defaultFilter: string;
    /** Whether the browser can save and load its state. */
    saveState: boolean;
    /** Whether every Start builds a new emulator instance, even for a game of the same console. */
    freshInstanceOnStart: boolean;
    /** Whether the Palette button (F8) is offered. */
    paletteButton: boolean;
    /** When the LCD colour-correction button is offered: never, only for colour games, or always. */
    colorCorrection: "never" | "color-only" | "always";
}

export const CONSOLES: Readonly<Record<ConsoleKind, ConsoleProfile>> = {
    nes: {
        frameFormat: "rgba",
        audio: { stereo: false, sampleScale: "nes" },
        filterFamily: "nes",
        defaultFilter: "ntsc",
        saveState: true,
        freshInstanceOnStart: false,
        paletteButton: true,
        colorCorrection: "never",
    },
    gb: {
        frameFormat: "rgba",
        audio: { stereo: false, sampleScale: "gb" },
        filterFamily: "gb",
        defaultFilter: "gameboy",
        saveState: true,
        freshInstanceOnStart: false,
        paletteButton: true,
        colorCorrection: "color-only",
    },
    gba: {
        frameFormat: "rgb",
        audio: { stereo: true, sampleScale: "gba" },
        filterFamily: "gba",
        defaultFilter: "stock",
        saveState: false,
        freshInstanceOnStart: true,
        paletteButton: false,
        colorCorrection: "always",
    },
    snes: {
        frameFormat: "rgba",
        audio: { stereo: true, sampleScale: "gba" },
        filterFamily: "nes",
        defaultFilter: "stock",
        saveState: true,
        freshInstanceOnStart: true,
        paletteButton: false,
        colorCorrection: "never",
    },
    // Picture (nr-yjxh.1), sound (nr-yjxh.2), controls (nr-yjxh.3), saves and save states (nr-yjxh.4).
    n64: {
        frameFormat: "rgba",
        audio: { stereo: true, sampleScale: "gba" },
        filterFamily: "nes",
        defaultFilter: "stock",
        saveState: true,
        freshInstanceOnStart: true,
        paletteButton: false,
        colorCorrection: "never",
    },
};
