/**
 * @vitest-environment jsdom
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { RUN_TO_CARD_DELAY_MS, RunToWait, runToWaitWords, type RunToEvent } from "./run_to_wait";

const LAST_LINE = "Pause (F5) stops it where it is.";

describe("runToWaitWords", () => {
    it("says what each Run to waits for, in the agreed words", () => {
        const cases: [RunToEvent, string, string][] = [
            ["frame", "Running to next frame…", "The game runs on until the next frame or a breakpoint."],
            ["vblank", "Running to VBlank…", "The game runs on until the next VBlank event or a breakpoint."],
            ["stat", "Running to STAT…", "The game runs on until the next STAT event or a breakpoint."],
            ["hblank", "Running to HBlank…", "The game runs on until the next HBlank event or a breakpoint."],
            ["timer", "Running to Timer…", "The game runs on until the next Timer event or a breakpoint."],
            ["irq", "Running to IRQ…", "The game runs on until the next IRQ event or a breakpoint."],
            ["scanline", "Running to next scanline…", "The game runs on until the next scanline or a breakpoint."],
        ];
        for (const [event, title, first] of cases) {
            expect(runToWaitWords(event, false)).toEqual({ tag: null, title, lines: [first, LAST_LINE], amberFirst: false });
        }
    });

    it("says the game is paused while it is, keeping the title", () => {
        expect(runToWaitWords("timer", true)).toEqual({
            tag: "Paused",
            title: "Running to Timer…",
            lines: ["The game is paused. When it resumes, it runs on until the next Timer event or a breakpoint.", LAST_LINE],
            amberFirst: false,
        });
        expect(runToWaitWords("irq", true)).toEqual({
            tag: "Paused",
            title: "Running to IRQ…",
            lines: ["The game is paused. When it resumes, it runs on until the next IRQ event or a breakpoint.", LAST_LINE],
            amberFirst: false,
        });
        expect(runToWaitWords("frame", true).lines[0]).toBe(
            "The game is paused. When it resumes, it runs on until the next frame or a breakpoint.",
        );
    });
});

describe("RunToWait", () => {
    let panel: HTMLElement;
    let paused: boolean;
    let wait: RunToWait;

    /** The panel as the GB page draws it: the buttons, then everything below them. */
    function draw() {
        panel.innerHTML =
            `<div class="debugger-controls"><button>Run to Timer</button></div>` +
            `<div class="gb-dbg-below"><div class="debugger-body">Frame 209</div></div>`;
        wait.decorate();
    }
    const below = () => panel.querySelector(".gb-dbg-below")!;
    const card = () => panel.querySelector<HTMLElement>(".dbg-wait-card");

    beforeEach(() => {
        vi.useFakeTimers();
        panel = document.createElement("div");
        paused = false;
        wait = new RunToWait(panel, () => paused);
        draw();
    });
    afterEach(() => vi.useRealTimers());

    it("shows nothing for the first half second, then the card over the dimmed stop", () => {
        wait.start("timer");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS - 1);
        expect(card()).toBeNull();
        expect(below().classList.contains("dbg-waiting")).toBe(false);
        vi.advanceTimersByTime(1);
        expect(below().classList.contains("dbg-waiting")).toBe(true);
        expect(card()!.parentElement).toBe(below());
        expect(card()!.querySelector(".dbg-wait-title")!.textContent).toBe("Running to Timer…");
        expect([...card()!.querySelectorAll("p")].map((p) => p.textContent)).toEqual([
            "The game runs on until the next Timer event or a breakpoint.",
            LAST_LINE,
        ]);
        expect(card()!.querySelector(".dbg-wait-paused")).toBeNull();
    });

    it("is not focusable and has no button", () => {
        wait.start("vblank");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        expect(card()!.hasAttribute("tabindex")).toBe(false);
        expect(card()!.querySelector("button, a, input")).toBeNull();
        expect(card()!.getAttribute("role")).toBe("status");
    });

    it("says Paused while the game is, and runs on again once resumed", () => {
        wait.start("stat");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        paused = true;
        wait.decorate();
        expect(card()!.querySelector(".dbg-wait-paused")!.textContent).toBe("Paused");
        expect(card()!.querySelector("p")!.textContent).toBe(
            "The game is paused. When it resumes, it runs on until the next STAT event or a breakpoint.",
        );
        paused = false;
        wait.decorate();
        expect(card()!.querySelector(".dbg-wait-paused")).toBeNull();
        expect(panel.querySelectorAll(".dbg-wait-card")).toHaveLength(1);
    });

    it("comes back after the panel is drawn again", () => {
        wait.start("timer");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        draw();
        expect(card()).not.toBeNull();
        expect(below().classList.contains("dbg-waiting")).toBe(true);
    });

    it("goes when the wait ends, and a late timer does not bring it back", () => {
        wait.start("timer");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        wait.end();
        expect(card()).toBeNull();
        expect(below().classList.contains("dbg-waiting")).toBe(false);
        expect(wait.waiting).toBe(false);

        wait.start("timer");
        wait.end();
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS * 2);
        expect(card()).toBeNull();
    });

    it("gives another Run to its own half second", () => {
        wait.start("timer");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        wait.start("vblank");
        expect(card()).toBeNull();
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        expect(card()!.querySelector(".dbg-wait-title")!.textContent).toBe("Running to VBlank…");
    });

    const TIMER_OFF =
        "The game has the H/V timer interrupt turned off ($4200), so there is no IRQ to stop at until it turns it on.";
    const NORMAL = "The game runs on until the next IRQ event or a breakpoint.";
    const first = () => card()!.querySelector("p")!;

    it("says why while the timer interrupt is off, running and paused", () => {
        wait.start("irq", () => true);
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        expect(first().textContent).toBe(TIMER_OFF);
        expect(first().className).toBe("dbg-wait-why");
        expect(card()!.querySelectorAll("p")[1].textContent).toBe("Pause (F5) stops it where it is.");
        paused = true;
        wait.decorate();
        expect(card()!.querySelector(".dbg-wait-paused")!.textContent).toBe("Paused");
        expect(first().textContent).toBe(TIMER_OFF);
    });

    it("follows the game turning the timer on and off", () => {
        let off = true;
        wait.start("irq", () => off);
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        off = false;
        wait.refresh();
        expect(first().textContent).toBe(NORMAL);
        expect(first().className).toBe("");
        off = true;
        wait.refresh();
        expect(first().textContent).toBe(TIMER_OFF);
    });

    it("leaves the card alone while the setting stays, so it is announced once", () => {
        wait.start("irq", () => true);
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        const drawn = card();
        wait.refresh();
        expect(card()).toBe(drawn);
    });

    it("does not ask about the timer before the card shows, or after the wait", () => {
        const off = vi.fn(() => true);
        wait.start("irq", off);
        wait.refresh();
        expect(off).not.toHaveBeenCalled();
        wait.end();
        wait.refresh();
        expect(card()).toBeNull();
        expect(off).not.toHaveBeenCalled();
    });

    it("sits on the GBA panel too", () => {
        panel.innerHTML = `<div class="debugger-controls"></div><div class="gba-dbg-below"></div>`;
        wait.start("hblank");
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        expect(panel.querySelector(".gba-dbg-below .dbg-wait-card")).not.toBeNull();
    });

    it("puts the running state on the panel when the page says the game runs, even on the NES panel with no below", () => {
        let running = true;
        const nes = document.createElement("div");
        nes.innerHTML =
            `<div class="debugger-controls"><button id="dbg-continue">Continue (F5)</button></div>` +
            `<div class="debugger-body">Code</div>`;
        const nesWait = new RunToWait(nes, () => false, () => running);
        nesWait.decorate();
        expect(nes.querySelector("#dbg-continue")!.textContent).toBe("Pause (F5)");
        expect(nes.classList.contains("dbg-running")).toBe(true);
        expect(nes.querySelector(".dbg-run-line")).not.toBeNull();
        running = false;
        nesWait.decorate();
        expect(nes.querySelector("#dbg-continue")!.textContent).toBe("Continue (F5)");
        expect(nes.querySelector(".dbg-run-line")).toBeNull();
    });

    it("shows no running line while its own Run to is on its way", () => {
        const runningWait = new RunToWait(panel, () => false, () => true);
        runningWait.start("timer");
        expect(panel.querySelector(".dbg-run-line")).toBeNull();
        vi.advanceTimersByTime(RUN_TO_CARD_DELAY_MS);
        expect(panel.querySelector(".dbg-run-line")).toBeNull();
        expect(card()).not.toBeNull();
        runningWait.end();
        expect(panel.querySelector(".dbg-run-line")).not.toBeNull();
    });
});
