/**
 * The one list of consoles the web frontend runs, and what the web layer does differently for each.
 *
 * Adding a console to the web is one row here plus its wasm binding (and that binding's arm of
 * `ActiveEmulator` in app.ts). The library's filter and badges, the keys and controls panel's chips
 * and Settings' keyboard buttons are drawn from this table. Its ROM extensions are not here: they are a row in Rust's
 * `platform::rom_extensions`, which reaches the page through the binding. Nor are the keys its
 * players are shown: Rust renders them from `platform::key_bindings` (see player_keys.ts). Facts the
 * core reports at runtime — screen size, frame rate, the audio sample rate it is configured to —
 * stay with the binding and are not copied here.
 */

import type { RunSystem } from "../rom/autorun_file";

export const CONSOLE_KINDS = ["nes", "gb", "gba", "snes", "n64"] as const;

export type ConsoleKind = (typeof CONSOLE_KINDS)[number];

export interface ConsoleProfile {
    /**
     * The short name on its badge, its library filter button and its chips. Recent games are stored
     * with it, so a card kept before a rename keeps the old name and loses its colour.
     */
    label: string;
    /** The badge's background colour. */
    badgeColor: string;
    /** The badge of a game shown in colour, where the console has a colour sibling: the Game Boy Color. */
    colorVariant: { label: string; badgeColor: string } | null;
    /** The full name, shown where the short one is not enough (a library card's tip), or none. */
    fullName: string | null;
    /** What each game started says once while support is experimental, or null when it is not. */
    experimentalNote: string | null;
    /** The console an autorun file records for its games, or null when it records no runs. */
    runSystem: RunSystem | null;
    /** Whether Play together is greyed, as not available yet, while its game runs. */
    playTogetherNotYet: boolean;
    /** Whether the browser keeps what its games write to their cartridge's save. */
    keepsCartridgeSave: boolean;
    /** Whether the frame can change size under the same screen, so the texture follows it. */
    frameSizeFollowsPicture: boolean;
    /** Whether Settings lists its keyboard keys. */
    keyListInSettings: boolean;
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
        label: "NES",
        badgeColor: "#f0a9a0",
        colorVariant: null,
        fullName: null,
        experimentalNote: null,
        runSystem: "nes",
        playTogetherNotYet: false,
        keepsCartridgeSave: false,
        frameSizeFollowsPicture: false,
        keyListInSettings: true,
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
        label: "GB",
        badgeColor: "#9fd38a",
        colorVariant: { label: "GBC", badgeColor: "#c7a2f0" },
        fullName: null,
        experimentalNote: null,
        runSystem: "gb",
        playTogetherNotYet: false,
        keepsCartridgeSave: false,
        frameSizeFollowsPicture: false,
        keyListInSettings: true,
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
        label: "GBA",
        badgeColor: "#8fa3f5",
        colorVariant: null,
        fullName: null,
        experimentalNote: null,
        runSystem: "gba",
        playTogetherNotYet: false,
        keepsCartridgeSave: false,
        frameSizeFollowsPicture: false,
        keyListInSettings: true,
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
        label: "SNES",
        badgeColor: "#d9b2e8",
        colorVariant: null,
        fullName: null,
        experimentalNote: null,
        runSystem: "snes",
        playTogetherNotYet: false,
        keepsCartridgeSave: false,
        frameSizeFollowsPicture: true,
        keyListInSettings: true,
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
        label: "N64",
        badgeColor: "#f5c97a",
        colorVariant: null,
        fullName: "Nintendo 64",
        experimentalNote: "Nintendo 64 support is experimental: games may slow down in places.",
        runSystem: null,
        playTogetherNotYet: true,
        keepsCartridgeSave: true,
        frameSizeFollowsPicture: true,
        keyListInSettings: false,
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
