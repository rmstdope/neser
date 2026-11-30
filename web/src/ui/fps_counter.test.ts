/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";
import { drawFpsCounter, fitFpsCounter, fpsCounterChoice, fpsCounterTexts, NAME_KEEPS_PX } from "./fps_counter";

describe("fpsCounterTexts", () => {
    it("Given a measured second, Then the full counter is today's text and the short one the rounded rate and fps", () => {
        expect(fpsCounterTexts(60.06, 4.0, 0.1)).toEqual({ full: "60.1 fps | emu 4.0ms | gl 0.1ms", short: "60 fps" });
    });

    it("Given a rate just under a whole number, Then the short counter rounds it", () => {
        expect(fpsCounterTexts(59.6, 12.34, 1.25).short).toBe("60 fps");
        expect(fpsCounterTexts(18.2, 30, 2).short).toBe("18 fps");
    });
});

describe("drawFpsCounter", () => {
    it("Given a desktop, Then the chip holds the full and the short counter and its hint is the full counter", () => {
        const chip = document.createElement("span");
        drawFpsCounter(chip, 60.06, 4.0, 0.1, false);

        expect(chip.querySelector(".fps-full")?.textContent).toBe("60.1 fps | emu 4.0ms | gl 0.1ms");
        expect(chip.querySelector(".fps-short")?.textContent).toBe("60 fps");
        expect(chip.dataset.tip).toBe("60.1 fps | emu 4.0ms | gl 0.1ms");
    });

    it("Given a phone, Then the chip is the whole number with no hint, as today", () => {
        const chip = document.createElement("span");
        drawFpsCounter(chip, 60.06, 4.0, 0.1, false);
        drawFpsCounter(chip, 59.6, 4.0, 0.1, true);

        expect(chip.textContent).toBe("60");
        expect(chip.children).toHaveLength(0);
        expect(chip.hasAttribute("data-tip")).toBe(false);
    });
});

describe("fitFpsCounter", () => {
    /** A bar whose chip is `full` px wide as drawn and `short` px as the short counter. */
    function barWith(slotWidth: number, full: number, short: number, titleWidth = 0, badgeWidth = 0) {
        const slot = document.createElement("span");
        const chip = document.createElement("span");
        const title = document.createElement("div");
        const badge = document.createElement("span");
        slot.append(chip);
        title.append(badge);
        Object.defineProperty(slot, "clientWidth", { value: slotWidth, configurable: true });
        Object.defineProperty(title, "clientWidth", { value: titleWidth, configurable: true });
        Object.defineProperty(badge, "offsetWidth", { value: badgeWidth });
        Object.defineProperty(chip, "offsetWidth", { get: () => (chip.classList.contains("fps-short-only") ? short : full) });
        return { slot, chip, title, badge };
    }

    it("Given room for the full counter and the name, Then the chip shows as drawn", () => {
        const bar = barWith(300, 300, 75, 30 + NAME_KEEPS_PX, 30);
        fitFpsCounter(bar, false);
        expect(bar.chip.className).toBe("");
    });

    it("Given the slot narrower than the full counter with the name gone, Then the short counter shows, and the full one again once there is room", () => {
        const bar = barWith(286, 300, 75, 30, 30);
        fitFpsCounter(bar, false);
        expect(bar.chip.classList.contains("fps-short-only")).toBe(true);

        Object.defineProperty(bar.slot, "clientWidth", { value: 300 + NAME_KEEPS_PX });
        fitFpsCounter(bar, false);
        expect(bar.chip.className).toBe("");
    });

    it("Given a slot narrower than the short counter, Then the chip hides whole, and shows again once there is room", () => {
        const bar = barWith(60, 75, 75);
        fitFpsCounter(bar, false);
        expect(bar.chip.classList.contains("fps-gone")).toBe(true);

        Object.defineProperty(bar.slot, "clientWidth", { value: 80 });
        fitFpsCounter(bar, false);
        expect(bar.chip.className).toBe("");
    });

    it("Given a phone, Then the chip always shows, since it sits fixed outside its slot", () => {
        const bar = barWith(0, 30, 30);
        bar.chip.classList.add("fps-gone");
        fitFpsCounter(bar, true);
        expect(bar.chip.className).toBe("");
    });
});

describe("fpsCounterChoice", () => {
    // The room is the counter's slot plus everything in the title after its badge (nr-836u).
    it("Given room for the full counter and some of the name, Then the counter is shown as it is", () => {
        expect(fpsCounterChoice(300 + NAME_KEEPS_PX, 300, 75)).toBe("as-is");
    });

    it("Given room for the full counter but not for the name beside it, Then the short counter shows, so the name keeps room", () => {
        expect(fpsCounterChoice(300 + NAME_KEEPS_PX - 1, 300, 75)).toBe("short");
        expect(fpsCounterChoice(286, 300, 75)).toBe("short");
    });

    it("Given room for the short counter only, Then the short counter shows, the name giving way first", () => {
        expect(fpsCounterChoice(75, 300, 75)).toBe("short");
    });

    it("Given less room than the short counter, Then the counter hides", () => {
        expect(fpsCounterChoice(74, 300, 75)).toBe("gone");
    });

    it("Given a narrow window, where the counter already is the short one, Then it shows while it fits and hides whole after the name has gone", () => {
        expect(fpsCounterChoice(75, 75, 75)).toBe("as-is");
        expect(fpsCounterChoice(74, 75, 75)).toBe("gone");
    });
});
