/**
 * @vitest-environment jsdom
 */
/**
 * Adding a console to the web is one row in the console table (its ROM extensions are a row in
 * Rust's table, which reaches the page through the wasm binding): every module that behaves
 * differently per console must pick a new row up without being edited. The table is replaced
 * here by the real one plus a made-up console, "next", whose every column is distinctive.
 */
import { describe, expect, it, vi } from "vitest";
import type { ConsoleKind, ConsoleProfile } from "./consoles";

vi.mock("./consoles", async (importOriginal) => {
    const real = await importOriginal<typeof import("./consoles")>();
    const next: ConsoleProfile = {
        frameFormat: "rgb",
        audio: { stereo: true, sampleScale: "gba" },
        filterFamily: "gb",
        defaultFilter: "gameboy",
        saveState: true,
        freshInstanceOnStart: true,
        paletteButton: true,
        colorCorrection: "always",
        label: "NXT",
        badgeColor: "#010203",
        colorVariant: null,
        fullName: "Next Console",
        experimentalNote: "Next Console support is experimental.",
        runSystem: null,
        playTogetherNotYet: true,
        keepsCartridgeSave: true,
        frameSizeFollowsPicture: true,
        keyListInSettings: true,
    };
    const kinds = [...real.CONSOLE_KINDS, "next"];
    const consoles = { ...real.CONSOLES, next };
    return {
        ...real,
        CONSOLE_KINDS: kinds,
        CONSOLES: consoles,
    };
});

const NEXT = "next" as unknown as ConsoleKind;

describe("a console added as one table row", () => {
    it("has its ROMs recognised and named in the supported list once the table names it", async () => {
        const { installRomExtensionTable, webRomConsoleKindForName, supportedRomExtensionsText } = await import(
            "../rom/rom_extensions"
        );
        const { ROM_EXTENSION_TABLE } = await import("../rom/rom_extension_table.fixture");
        installRomExtensionTable([...ROM_EXTENSION_TABLE, ["nxt", "next"]]);
        expect(webRomConsoleKindForName("GAME.NXT")).toBe("next");
        expect(supportedRomExtensionsText()).toBe(".nes, .gb, .gbc, .cgb, .gba, .sfc, .smc, .z64, .n64, .v64, .nxt");
    });

    it("gets a fresh instance on every Start when its row asks for one", async () => {
        const { shouldCreateFreshEmulatorForRomStart } = await import("../rom/emulator_lifecycle");
        expect(shouldCreateFreshEmulatorForRomStart(NEXT, NEXT)).toBe(true);
    });

    it("offers save states when its row says so", async () => {
        const { supportsWebSaveState } = await import("../save-state/save_state_support");
        expect(supportsWebSaveState(NEXT)).toBe(true);
    });

    it("cycles its row's filter family and starts on its default filter", async () => {
        const { filterKeysForConsole, defaultFilterForConsole } = await import("../display/filters");
        const filters = {
            stock: { name: "None", type: "single" },
            ntsc: { name: "NTSC", type: "ntsc" },
            gameboy: { name: "Game Boy", type: "gb" },
        };
        expect(filterKeysForConsole(Object.keys(filters), filters, NEXT)).toEqual(["stock", "gameboy"]);
        expect(defaultFilterForConsole(NEXT)).toBe("gameboy");
    });

    it("shows the Palette and Colors buttons its row asks for", async () => {
        const { paletteButtonVisible } = await import("../display/palette_button");
        const { cgbColorButtonVisible } = await import("../display/cgb_color_correction");
        expect(paletteButtonVisible({ kind: NEXT, label: "Palette", running: true, paused: false })).toBe(true);
        expect(cgbColorButtonVisible({ kind: NEXT, isColor: false, running: true, paused: false })).toBe(true);
    });

    it("shows the keys the key table gives it on the keys and controls panel's controller", async () => {
        const { installPlayerKeyTable } = await import("./player_keys");
        const { helpPadKeys, renderPad } = await import("../ui/help_panel");
        installPlayerKeyTable([["next", ["Q: Next"]]]);
        const pad = document.createElement("div");
        renderPad(pad, helpPadKeys(NEXT, 0));
        expect([...pad.querySelectorAll('[data-button="Next"] kbd')].map((k) => k.textContent)).toEqual(["Q"]);
    });

    it("plays stereo when its row says so", async () => {
        const { getPlaybackAudioSamples } = await import("../audio/playback_samples");
        const stereo = new Float32Array([0.1, -0.1]);
        const playback = getPlaybackAudioSamples(NEXT, {
            get_audio_samples: () => new Float32Array([0]),
            get_audio_samples_stereo: () => stereo,
        });
        expect(playback).toEqual({ channels: 2, samples: stereo });
    });

    it("scales its mono samples with its row's normalizer", async () => {
        const { monoSampleNormalizer } = await import("../audio/audio_normalizer");
        // "gba" scale: bipolar with the output gain (0.75), not the NES unipolar or the plain Game Boy clamp.
        expect(monoSampleNormalizer(NEXT, 1.177)(-0.5)).toBeCloseTo(-0.375);
    });

    it("is filtered to by its own library button, named by its row", async () => {
        const { appendConsoleButtons } = await import("../ui/console_buttons");
        const { filterLibrary, groupLibrary, renderLibrary } = await import("../ui/library");
        const group = document.createElement("div");
        appendConsoleButtons(group, "system", [NEXT]);
        expect([...group.querySelectorAll("button")].map((b) => [b.textContent, b.dataset.system])).toEqual([["NXT", "next"]]);
        const groups = groupLibrary([{ path: "a.nxt", url: "u" }, { path: "b.nes", url: "v" }], (name) =>
            name.endsWith(".nxt") ? NEXT : "nes"
        );
        const shown = filterLibrary(groups, { query: "", system: NEXT });
        expect(shown.flatMap((g) => g.roms.map((r) => r.title))).toEqual(["a"]);
        const list = document.createElement("div");
        renderLibrary(list, shown, "", NEXT, () => {});
        const badge = list.querySelector<HTMLElement>(".sys-badge")!;
        expect([badge.textContent, badge.dataset.system, badge.style.backgroundColor]).toEqual(["NXT", "NXT", "rgb(1, 2, 3)"]);
        expect(list.querySelector(".library-item-console")!.textContent).toBe("Next Console");
        renderLibrary(list, [], "", NEXT, () => {});
        expect(list.textContent).toBe("No NXT test ROMs are bundled with this build.");
    });

    it("has a chip on the keys and controls panel", async () => {
        const { helpChips } = await import("../ui/help_panel");
        expect(helpChips("nes", 0, 1).map((c) => c.label)).toEqual(["NES · Player 1", "GB", "GBA", "SNES", "N64", "NXT"]);
        expect(helpChips(NEXT, 0, 1)[0].label).toBe("NXT · Player 1");
    });

    it("follows its frame's size when its row says so", async () => {
        const { followsFrameSize } = await import("../display/frame_size");
        expect(followsFrameSize(NEXT)).toBe(true);
    });

    it("lists its keys in Settings when its row says so", async () => {
        const { installPlayerKeyTable } = await import("./player_keys");
        const { settingsKeyTexts } = await import("../ui/settings_panel");
        installPlayerKeyTable([["next", ["Q: Next"]]]);
        expect(settingsKeyTexts(NEXT)).toEqual(["Q: Next"]);
    });
});
