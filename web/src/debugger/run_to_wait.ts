/**
 * The waiting card (nr-8q1n): a Run to that has not stopped within half a second says what the
 * debugger is still waiting for, over the dimmed stop it was pressed at. Its title and first line
 * are the desktop's too (`src/platform/debugging/run_to_wait.rs`); the last line is the browser's own
 * since Continue there became Pause (nr-fqll). Both are pinned to the agreed words by their tests.
 */

import { decorateDebuggerRun } from "./debugger_run";

/** The event a Run to button waits for. */
/** `irq` is the SNES H/V timer interrupt; `scanline` is the SNES panel's Run to next scanline. */
export type RunToEvent = "frame" | "scanline" | "vblank" | "stat" | "hblank" | "timer" | "irq";

/** How long a Run to may take before the card shows, so a quick one never flashes it. */
export const RUN_TO_CARD_DELAY_MS = 500;

export interface RunToWaitWords {
    /** "Paused" while the game is paused. */
    tag: string | null;
    title: string;
    lines: [string, string];
    /** The first line says why the run cannot stop, and is drawn in amber. */
    amberFirst: boolean;
}

/** A Run to IRQ's first line while the game has the timer interrupt turned off. */
const IRQ_TIMER_OFF =
    "The game has the H/V timer interrupt turned off ($4200), so there is no IRQ to stop at until it turns it on.";

const EVENTS: Record<RunToEvent, [name: string, until: string]> = {
    frame: ["next frame", "the next frame"],
    scanline: ["next scanline", "the next scanline"],
    vblank: ["VBlank", "the next VBlank event"],
    stat: ["STAT", "the next STAT event"],
    hblank: ["HBlank", "the next HBlank event"],
    timer: ["Timer", "the next Timer event"],
    irq: ["IRQ", "the next IRQ event"],
};

export function runToWaitWords(event: RunToEvent, paused: boolean, irqTimerOff = false): RunToWaitWords {
    const [name, until] = EVENTS[event];
    const first = paused
        ? `The game is paused. When it resumes, it runs on until ${until} or a breakpoint.`
        : `The game runs on until ${until} or a breakpoint.`;
    const amberFirst = irqTimerOff && event === "irq";
    return {
        tag: paused ? "Paused" : null,
        title: `Running to ${name}…`,
        lines: [amberFirst ? IRQ_TIMER_OFF : first, "Pause (F5) stops it where it is."],
        amberFirst,
    };
}

/** Everything below the button rows, on the GB, GBA and SNES panels alike. */
const BELOW = ".gb-dbg-below, .gba-dbg-below";
const WAITING = "dbg-waiting";
const CARD = "dbg-wait-card";

function cardElement(doc: Document, words: RunToWaitWords): HTMLElement {
    const card = doc.createElement("div");
    card.className = CARD;
    // Announced once by a screen reader; never focused, and nothing on it to press.
    card.setAttribute("role", "status");
    if (words.tag !== null) {
        const tag = doc.createElement("span");
        tag.className = "dbg-wait-paused";
        tag.textContent = words.tag;
        card.append(tag);
    }
    const title = doc.createElement("div");
    title.className = "dbg-wait-title";
    title.textContent = words.title;
    card.append(title);
    words.lines.forEach((line, i) => {
        const p = doc.createElement("p");
        if (i === 0 && words.amberFirst) p.className = "dbg-wait-why";
        p.textContent = line;
        card.append(p);
    });
    return card;
}

/**
 * The page's one Run to on its way, if any. `start` begins the half second; `decorate` puts the
 * card on the panel as it is drawn now (after every draw, and when the game pauses or resumes),
 * or takes it off once the wait has ended. It also puts on the running state (nr-fqll) whenever
 * `isRunning` says the panel shows a game the debugger is not holding.
 * `refresh`, after every frame, redraws a Run to IRQ's card when the game has turned its timer
 * interrupt on or off.
 */
export class RunToWait {
    private event: RunToEvent | null = null;
    private due = false;
    private timer: ReturnType<typeof setTimeout> | null = null;
    private irqTimerOff: (() => boolean) | null = null;
    /** What the card on screen says about the timer; null with no card. */
    private drawnTimerOff: boolean | null = null;

    constructor(
        private readonly panel: HTMLElement,
        private readonly isPaused: () => boolean,
        private readonly isRunning: () => boolean = () => false,
    ) {}

    get waiting(): boolean {
        return this.event !== null;
    }

    /** `irqTimerOff`, for a Run to IRQ: whether the game has the timer interrupt turned off now. */
    start(event: RunToEvent, irqTimerOff: (() => boolean) | null = null): void {
        this.end();
        this.event = event;
        this.irqTimerOff = irqTimerOff;
        this.timer = setTimeout(() => {
            this.timer = null;
            this.due = true;
            this.decorate();
        }, RUN_TO_CARD_DELAY_MS);
        // The running line gives way to the Run to at once; its card follows after the half second.
        this.decorate();
    }

    end(): void {
        if (this.timer !== null) clearTimeout(this.timer);
        this.timer = null;
        this.event = null;
        this.irqTimerOff = null;
        this.due = false;
        this.decorate();
    }

    /** Redraws the card only if the timer setting it speaks of has changed, so it is announced once. */
    refresh(): void {
        if (this.drawnTimerOff !== null && this.irqTimerOff?.() !== this.drawnTimerOff) this.decorate();
    }

    decorate(): void {
        decorateDebuggerRun(this.panel, {
            running: this.isRunning(),
            runToOnItsWay: this.waiting,
            paused: this.isPaused(),
        });
        const below = this.panel.querySelector<HTMLElement>(BELOW);
        if (!below) return;
        below.querySelector(`:scope > .${CARD}`)?.remove();
        const show = this.due && this.event !== null;
        below.classList.toggle(WAITING, show);
        this.drawnTimerOff = null;
        if (!show) return;
        const timerOff = this.irqTimerOff?.();
        this.drawnTimerOff = timerOff ?? null;
        const words = runToWaitWords(this.event!, this.isPaused(), timerOff);
        below.append(cardElement(this.panel.ownerDocument, words));
    }
}
