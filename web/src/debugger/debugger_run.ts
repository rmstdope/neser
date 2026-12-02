/**
 * The debugger panel while the game runs under it (nr-fqll): Continue leaves the panel open, the
 * button turns into Pause, the steps grey out, and the last stop stays at half brightness with a
 * line saying how to stop the game again. Shared by the NES, Game Boy, GBA and SNES panels; the page
 * applies it after every draw through `RunToWait.decorate()`.
 */

export const CONTINUE_LABEL = "Continue (F5)";
export const PAUSE_LABEL = "Pause (F5)";

export interface RunningLineWords {
    text: string;
}

/** There is one pause (nr-4k3v): the line never says the game is paused. */
export function runningLineWords(): RunningLineWords {
    return { text: "Running. Pause (F5) stops it where it is." };
}

/** What F5, and the Continue/Pause button, does: it never closes the panel. */
export type DebuggerF5 = "open" | "continue" | "pause";

export function debuggerF5Action(panelShown: boolean, held: boolean): DebuggerF5 {
    if (!panelShown) return "open";
    return held ? "continue" : "pause";
}

/**
 * What the game controls show (nr-4k3v): stopped while the game's own pause is on, or while the open
 * debugger holds the game. The debugger's stop is the same pause as the bar's.
 */
export function controlsPaused(paused: boolean, panelShown: boolean, held: boolean): boolean {
    return paused || (panelShown && held);
}

/**
 * What the game controls' Pause, Resume and Space do: with the panel open they are F5's Pause and
 * Continue; with it closed they toggle the game's own pause.
 */
export type BarPause = "toggle" | "continue" | "pause";

export function barPauseAction(panelShown: boolean, held: boolean): BarPause {
    return panelShown ? (held ? "continue" : "pause") : "toggle";
}

export interface DebuggerRunState {
    /** The panel shows and the debugger does not hold the game. */
    running: boolean;
    /** A Run to is on its way: its own card, not the running line, says so. */
    runToOnItsWay: boolean;
}

const RUN_BUTTONS = "#dbg-continue, #gdbg-continue";
const STEP_BUTTONS = "#dbg-step-over, #dbg-step-into, #gdbg-step-over, #gdbg-step-into";
const RUNNING = "dbg-running";
const LINE = "dbg-run-line";

function lineElement(doc: Document, words: RunningLineWords): HTMLElement {
    const line = doc.createElement("div");
    line.className = LINE;
    // Announced once by a screen reader, as the waiting card is; nothing on it to press.
    line.setAttribute("role", "status");
    const text = doc.createElement("span");
    text.className = "dbg-run-text";
    text.textContent = words.text;
    line.append(text);
    return line;
}

/** Puts the running state on the panel as drawn now, or takes it off once the game is stopped. */
export function decorateDebuggerRun(panel: HTMLElement, state: DebuggerRunState): void {
    // The label changes on the same button, so keyboard focus stays on it.
    panel.querySelectorAll<HTMLButtonElement>(RUN_BUTTONS).forEach((button) => {
        const label = state.running ? PAUSE_LABEL : CONTINUE_LABEL;
        if (button.textContent !== label) button.textContent = label;
    });
    panel.querySelectorAll<HTMLButtonElement>(STEP_BUTTONS).forEach((button) => {
        button.disabled = state.running;
    });
    panel.querySelectorAll(`:scope > .${LINE}`).forEach((line) => line.remove());
    const showLine = state.running && !state.runToOnItsWay;
    panel.classList.toggle(RUNNING, showLine);
    if (showLine) panel.append(lineElement(panel.ownerDocument, runningLineWords()));
}
