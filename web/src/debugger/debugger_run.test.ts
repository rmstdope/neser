/**
 * @vitest-environment jsdom
 */
import { beforeEach, describe, expect, it } from "vitest";
import {
    CONTINUE_LABEL,
    PAUSE_LABEL,
    barPauseAction,
    controlsPaused,
    debuggerF5Action,
    decorateDebuggerRun,
    runningLineWords,
} from "./debugger_run";
import { debuggerHeaderHtml } from "./debugger_header";

describe("the running state's words (nr-fqll)", () => {
    it("labels the button Continue while stopped and Pause while running", () => {
        expect(CONTINUE_LABEL).toBe("Continue (F5)");
        expect(PAUSE_LABEL).toBe("Pause (F5)");
    });

    it("says how to stop a running game", () => {
        expect(runningLineWords()).toEqual({ text: "Running. Pause (F5) stops it where it is." });
    });

});

describe("one pause (nr-4k3v)", () => {
    it("shows the controls stopped when the flag is set or an open debugger holds the game", () => {
        expect(controlsPaused(false, false, false)).toBe(false);
        expect(controlsPaused(true, false, false)).toBe(true);
        expect(controlsPaused(false, true, true)).toBe(true);
        expect(controlsPaused(false, true, false)).toBe(false);
        // A closed panel shows no stop, whatever the core says.
        expect(controlsPaused(false, false, true)).toBe(false);
    });

    it("routes the bar's Pause like F5 while the panel is open, and toggles the flag otherwise", () => {
        expect(barPauseAction(false, false)).toBe("toggle");
        expect(barPauseAction(false, true)).toBe("toggle");
        expect(barPauseAction(true, true)).toBe("continue");
        expect(barPauseAction(true, false)).toBe("pause");
    });
});

describe("debuggerF5Action", () => {
    it("opens a closed panel, stopped", () => {
        expect(debuggerF5Action(false, false)).toBe("open");
        expect(debuggerF5Action(false, true)).toBe("open");
    });

    it("lets a stopped game run on, and stops a running one, never closing the panel", () => {
        expect(debuggerF5Action(true, true)).toBe("continue");
        expect(debuggerF5Action(true, false)).toBe("pause");
    });
});

type Shape = { name: string; html: string; button: string; steps: [string, string] };

const SHAPES: Shape[] = [
    {
        name: "NES",
        html:
            `<div class="debugger-controls"><div class="debugger-controls-upper">` +
            `<button class="dbg-btn" id="dbg-continue">Continue (F5)</button>` +
            `<button class="dbg-btn" id="dbg-step-over">Step over (F10)</button>` +
            `<button class="dbg-btn" id="dbg-step-into">Step into (F11)</button></div>` +
            `<div class="debugger-controls-lower"><button class="dbg-btn" id="dbg-run-next-frame">Run to next frame</button></div></div>` +
            `<div class="debugger-body">Code</div>`,
        button: "#dbg-continue",
        steps: ["#dbg-step-over", "#dbg-step-into"],
    },
    {
        name: "Game Boy",
        html:
            `<div class="debugger-controls"><div class="debugger-controls-upper">` +
            `<button class="dbg-btn" id="dbg-continue">Continue (F5)</button>` +
            `<button class="dbg-btn" id="dbg-step-over">Step over (F10)</button>` +
            `<button class="dbg-btn" id="dbg-step-into">Step into (F11)</button></div></div>` +
            `<div class="gb-dbg-below"><div class="debugger-body">Code</div></div>`,
        button: "#dbg-continue",
        steps: ["#dbg-step-over", "#dbg-step-into"],
    },
    {
        name: "GBA",
        html:
            `<div class="gba-dbg-hit">Paused at breakpoint: PC=08000000</div>` +
            `<div class="debugger-controls"><div class="debugger-controls-upper">` +
            `<button class="dbg-btn" id="gdbg-continue">Continue (F5)</button>` +
            `<button class="dbg-btn" id="gdbg-step-over">Step over (F10)</button>` +
            `<button class="dbg-btn" id="gdbg-step-into">Step into (F11)</button></div></div>` +
            `<div class="gba-dbg-below"><div class="debugger-body">Code</div></div>`,
        button: "#gdbg-continue",
        steps: ["#gdbg-step-over", "#gdbg-step-into"],
    },
];

describe.each(SHAPES)("decorateDebuggerRun on the $name panel", (shape) => {
    let panel: HTMLElement;
    const q = <T extends HTMLElement>(selector: string) => panel.querySelector<T>(selector)!;
    const lines = () => panel.querySelectorAll(".dbg-run-line");

    beforeEach(() => {
        panel = document.createElement("div");
        panel.innerHTML = debuggerHeaderHtml() + shape.html;
        document.body.replaceChildren(panel);
    });

    it("leaves the header row and its × alone while running", () => {
        const header = q(".dbg-header").outerHTML;
        decorateDebuggerRun(panel, { running: true, runToOnItsWay: false });
        expect(q(".dbg-header").outerHTML).toBe(header);
        expect(panel.firstElementChild).toBe(q(".dbg-header"));
    });

    it("turns the same button into Pause (F5), keeping its focus, and greys the steps while running", () => {
        const button = q<HTMLButtonElement>(shape.button);
        button.focus();
        decorateDebuggerRun(panel, { running: true, runToOnItsWay: false });
        expect(q(shape.button)).toBe(button);
        expect(button.textContent).toBe("Pause (F5)");
        expect(document.activeElement).toBe(button);
        for (const step of shape.steps) expect(q<HTMLButtonElement>(step).disabled).toBe(true);
        expect(button.disabled).toBe(false);
    });

    it("dims the last stop and says it runs on, in one line at the panel's end", () => {
        decorateDebuggerRun(panel, { running: true, runToOnItsWay: false });
        decorateDebuggerRun(panel, { running: true, runToOnItsWay: false });
        expect(panel.classList.contains("dbg-running")).toBe(true);
        expect(lines()).toHaveLength(1);
        const line = lines()[0] as HTMLElement;
        expect(panel.lastElementChild).toBe(line);
        expect(line.getAttribute("role")).toBe("status");
        expect(line.textContent).toBe("Running. Pause (F5) stops it where it is.");
        expect(line.querySelector(".dbg-wait-paused")).toBeNull();
    });

    it("leaves the running line and the dimming to the waiting card while a Run to is on its way", () => {
        decorateDebuggerRun(panel, { running: true, runToOnItsWay: true });
        expect(q(shape.button).textContent).toBe("Pause (F5)");
        for (const step of shape.steps) expect(q<HTMLButtonElement>(step).disabled).toBe(true);
        expect(panel.classList.contains("dbg-running")).toBe(false);
        expect(lines()).toHaveLength(0);
    });

    it("comes back to Continue (F5) at full brightness when stopped", () => {
        decorateDebuggerRun(panel, { running: true, runToOnItsWay: false });
        decorateDebuggerRun(panel, { running: false, runToOnItsWay: false });
        expect(q(shape.button).textContent).toBe("Continue (F5)");
        for (const step of shape.steps) expect(q<HTMLButtonElement>(step).disabled).toBe(false);
        expect(panel.classList.contains("dbg-running")).toBe(false);
        expect(lines()).toHaveLength(0);
    });
});
