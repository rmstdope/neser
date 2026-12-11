import { describe, expect, it } from "vitest";
import { cgbColorButtonVisible, createCgbColorControl } from "./cgb_color_correction";

describe("cgbColorButtonVisible", () => {
    it("is shown while a colour Game Boy game is running", () => {
        expect(cgbColorButtonVisible({ kind: "gb", isColor: true, running: true, paused: false })).toBe(true);
    });

    it("is hidden when no game is loaded", () => {
        expect(cgbColorButtonVisible({ kind: null, isColor: false, running: false, paused: false })).toBe(false);
    });

    it("is hidden for a Game Boy game shown in black and white", () => {
        expect(cgbColorButtonVisible({ kind: "gb", isColor: false, running: true, paused: false })).toBe(false);
    });

    it("is hidden for NES and SNES games", () => {
        for (const kind of ["nes", "snes"] as const) {
            expect(cgbColorButtonVisible({ kind, isColor: true, running: true, paused: false })).toBe(false);
        }
    });

    it("is shown while a Game Boy Advance game is running", () => {
        expect(cgbColorButtonVisible({ kind: "gba", isColor: false, running: true, paused: false })).toBe(true);
    });

    it("keeps its place while a Game Boy Advance game is paused, and is hidden once it is stopped", () => {
        expect(cgbColorButtonVisible({ kind: "gba", isColor: false, running: true, paused: true })).toBe(true);
        expect(cgbColorButtonVisible({ kind: "gba", isColor: false, running: false, paused: false })).toBe(false);
    });

    it("is hidden once the colour game has been stopped", () => {
        expect(cgbColorButtonVisible({ kind: "gb", isColor: true, running: false, paused: false })).toBe(false);
    });
});

describe("createCgbColorControl", () => {
    /** The running game's colour correction as the game host offers it: read from its facts, set by a message. */
    function setup() {
        const events: string[] = [];
        let coreState = false;
        const label = () => (coreState ? "core:on" : "core:off");
        const core = {
            colorCorrection: () => coreState,
            setColorCorrection: async (enabled: boolean) => {
                events.push(`set:${enabled}`);
                coreState = enabled;
                return label();
            },
        };
        const control = createCgbColorControl({
            refreshButton: () => events.push(`button:${label()}`),
            showMessage: (message) => events.push(`message:${message}`)
        });
        return { control, core, events, setCore: (enabled: boolean) => (coreState = enabled) };
    }

    it("starts at Raw on each page load", () => {
        expect(setup().control.enabled()).toBe(false);
    });

    it("a button click switches the running game, then relabels and shows the core's words", async () => {
        const { control, core, events } = setup();
        await control.click(core);
        expect(core.colorCorrection()).toBe(true);
        expect(control.enabled()).toBe(true);
        expect(events).toEqual(["set:true", "button:core:on", "message:core:on"]);
        await control.click(core);
        expect(core.colorCorrection()).toBe(false);
        expect(events.slice(3)).toEqual(["set:false", "button:core:off", "message:core:off"]);
    });

    it("follows the game's state without a message, so F8's choice carries to the next game", () => {
        const { control, events } = setup();
        control.follow(true);
        expect(control.enabled()).toBe(true);
        expect(events).toEqual([]);
    });

    it("a click switches from the game's state, even one F8 changed", async () => {
        const { control, core, setCore } = setup();
        setCore(true);
        await control.click(core);
        expect(core.colorCorrection()).toBe(false);
        expect(control.enabled()).toBe(false);
    });

    it("stays in its place while paused (the app disables it), so the control bar does not shift", () => {
        expect(cgbColorButtonVisible({ kind: "gb", isColor: true, running: true, paused: true })).toBe(true);
    });
});
