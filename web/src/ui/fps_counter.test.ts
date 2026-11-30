/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";
import { drawFpsCounter, fitFpsCounter, fpsCounterTexts } from "./fps_counter";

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
    function chipIn(slotWidth: number, chipWidth: number) {
        const slot = document.createElement("span");
        const chip = document.createElement("span");
        slot.append(chip);
        Object.defineProperty(slot, "clientWidth", { value: slotWidth, configurable: true });
        Object.defineProperty(chip, "offsetWidth", { value: chipWidth });
        return { slot, chip };
    }

    it("Given a slot as wide as the chip, Then the chip shows", () => {
        const { slot, chip } = chipIn(75, 75);
        fitFpsCounter(slot, chip, false);
        expect(chip.style.visibility).toBe("");
    });

    it("Given a slot narrower than the chip, Then the chip hides whole, and shows again once there is room", () => {
        const { slot, chip } = chipIn(60, 75);
        fitFpsCounter(slot, chip, false);
        expect(chip.style.visibility).toBe("hidden");

        Object.defineProperty(slot, "clientWidth", { value: 80 });
        fitFpsCounter(slot, chip, false);
        expect(chip.style.visibility).toBe("");
    });

    it("Given a phone, Then the chip always shows, since it sits fixed outside its slot", () => {
        const { slot, chip } = chipIn(0, 30);
        fitFpsCounter(slot, chip, true);
        expect(chip.style.visibility).toBe("");
    });
});
