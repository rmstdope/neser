/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";
import { drawFpsCounter, fitFpsCounter, fpsCounterChoice, fpsCounterTexts, nameMinText } from "./fps_counter";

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

describe("nameMinText", () => {
    it("Given a long name, Then the shortest cut shown is four letters and the ellipsis", () => {
        expect(nameMinText("Super Mario Bros. 3")).toBe("Supe…");
    });

    it("Given a space among the first letters, Then it is not counted as a letter", () => {
        expect(nameMinText("The Legend of Zelda")).toBe("The L…");
        expect(nameMinText("F 1 Race")).toBe("F 1 Ra…");
    });

    it("Given a name of four letters or fewer, Then only the whole name will do", () => {
        expect(nameMinText("Tron")).toBe("Tron");
        expect(nameMinText("Go")).toBe("Go");
        expect(nameMinText("")).toBe("");
    });

    it("Given characters outside the basic plane, Then each counts once and none is split", () => {
        expect(nameMinText("🎮🎮🎮🎮🎮")).toBe("🎮🎮🎮🎮…");
    });
});

describe("fitFpsCounter", () => {
    const rect = (el: Element, width: () => number) => {
        el.getBoundingClientRect = () => ({ width: width() }) as DOMRect;
    };

    /**
     * A bar whose chip is `full` px wide as drawn and `short` px as the short counter, with a 20 px
     * badge. `room` is what the slot, the name and the file share. A character of the name is 10 px,
     * after its 10 px spacer.
     */
    function barWith(room: number, full: number, short: number, text = "Super Mario Bros. 3") {
        const slot = document.createElement("span");
        const chip = document.createElement("span");
        const title = document.createElement("div");
        const badge = document.createElement("span");
        const name = document.createElement("span");
        name.className = "game-name";
        name.textContent = text;
        slot.append(chip);
        title.append(badge, name);
        document.body.replaceChildren(title, slot);
        const size = { room };
        rect(slot, () => size.room);
        rect(title, () => 20);
        rect(badge, () => 20);
        rect(chip, () => (chip.classList.contains("fps-gone") ? 0 : chip.classList.contains("fps-short-only") ? short : full));
        // jsdom lays nothing out, so the shortest name's width is measured by this stand-in.
        const measureName = (_name: HTMLElement, shown: string) => 10 + 10 * [...shown].length;
        return { slot, chip, title, badge, name, size, measureName };
    }

    // "Supe…" is five characters: 60 px with the spacer.
    const MIN = 60;

    it("Given room for the full counter beside four letters of the name, Then both show as drawn", () => {
        const bar = barWith(300 + MIN, 300, 75);
        fitFpsCounter(bar, false);
        expect(bar.chip.className).toBe("");
        expect(bar.title.classList.contains("name-gone")).toBe(false);
        expect(bar.badge.hasAttribute("data-tip")).toBe(false);
    });

    it("Given room for the short counter beside four letters only, Then the short counter shows", () => {
        const bar = barWith(75 + MIN, 300, 75);
        fitFpsCounter(bar, false);
        expect(bar.chip.className).toBe("fps-short-only");
        expect(bar.title.classList.contains("name-gone")).toBe(false);
    });

    it("Given less than the counter beside four letters, Then the counter hides and the name stays", () => {
        const bar = barWith(75 + MIN - 1, 75, 75);
        fitFpsCounter(bar, false);
        expect(bar.chip.className).toBe("fps-gone");
        expect(bar.title.classList.contains("name-gone")).toBe(false);
    });

    it("Given less than four letters of room, Then the name goes, the badge's hint is the name, and the counter stays hidden", () => {
        const bar = barWith(MIN - 1, 40, 40);
        fitFpsCounter(bar, false);
        expect(bar.title.classList.contains("name-gone")).toBe(true);
        expect(bar.badge.dataset.tip).toBe("Super Mario Bros. 3");
        expect(bar.chip.className).toBe("fps-gone");
        expect(bar.name.textContent).toBe("Super Mario Bros. 3");
    });

    it("Given the room back, Then the name and counter return and the badge has no hint", () => {
        const bar = barWith(MIN - 1, 40, 40);
        fitFpsCounter(bar, false);
        bar.size.room = 40 + MIN;
        fitFpsCounter(bar, false);
        expect(bar.title.classList.contains("name-gone")).toBe(false);
        expect(bar.badge.hasAttribute("data-tip")).toBe(false);
        expect(bar.chip.className).toBe("");
    });

    it("Given no game, Then the counter shows wherever it fits and the badge has no hint", () => {
        const bar = barWith(75, 75, 75);
        bar.title.classList.add("hidden");
        fitFpsCounter(bar, false);
        expect(bar.chip.className).toBe("");
        expect(bar.title.classList.contains("name-gone")).toBe(false);
        expect(bar.badge.hasAttribute("data-tip")).toBe(false);
    });

    it("Given a phone, Then the chip and the name always show, with no badge hint", () => {
        const bar = barWith(0, 30, 30);
        bar.chip.classList.add("fps-gone");
        bar.title.classList.add("name-gone");
        bar.badge.dataset.tip = "Super Mario Bros. 3";
        fitFpsCounter(bar, true);
        expect(bar.chip.className).toBe("");
        expect(bar.title.classList.contains("name-gone")).toBe(false);
        expect(bar.badge.hasAttribute("data-tip")).toBe(false);
    });
});

describe("fpsCounterChoice", () => {
    // The room is the counter's slot plus everything in the title after its badge (nr-836u).
    it("Given room for the full counter beside the shortest name, Then the counter is shown as it is", () => {
        expect(fpsCounterChoice(360, 300, 75, 60)).toBe("as-is");
    });

    it("Given less than that, Then the short counter shows while it fits beside the shortest name", () => {
        expect(fpsCounterChoice(359, 300, 75, 60)).toBe("short");
        expect(fpsCounterChoice(135, 300, 75, 60)).toBe("short");
    });

    it("Given no room for either beside the shortest name, Then the counter hides before the name does", () => {
        expect(fpsCounterChoice(134, 300, 75, 60)).toBe("gone");
        expect(fpsCounterChoice(134, 75, 75, 60)).toBe("gone");
    });

    it("Given no room even for the shortest name, Then the counter does not take the name's place", () => {
        expect(fpsCounterChoice(59, 40, 40, 60)).toBe("gone");
    });

    it("Given no name, Then the counter shows wherever it fits", () => {
        expect(fpsCounterChoice(75, 75, 75, 0)).toBe("as-is");
        expect(fpsCounterChoice(74, 75, 75, 0)).toBe("gone");
    });
});
