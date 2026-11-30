// The speed counter in the top bar (nr-mykq): the full counter in a wide window, the short "60 fps"
// with the full one as its hint below about 1000 px (main.css switches which shows), and the
// phone's own small chip. Above 1000 px fitFpsCounter also turns it short when the full one would
// leave the game's name no room (nr-836u).

import { phoneFpsChip } from "./handheld";

/** The full counter, exactly as it has always read, and the short one: the rounded rate, then "fps". */
export function fpsCounterTexts(fps: number, emuMs: number, glMs: number): { full: string; short: string } {
    return {
        full: `${fps.toFixed(1)} fps | emu ${emuMs.toFixed(1)}ms | gl ${glMs.toFixed(1)}ms`,
        short: `${Math.round(fps)} fps`,
    };
}

/** Draws the counter chip: both texts and the full one as hint on a desktop, the phone's chip on a phone. */
export function drawFpsCounter(el: HTMLElement, fps: number, emuMs: number, glMs: number, handheld: boolean): void {
    if (handheld) {
        el.textContent = phoneFpsChip(fps, false);
        el.removeAttribute("data-tip");
        return;
    }
    const { full, short } = fpsCounterTexts(fps, emuMs, glMs);
    const fullEl = document.createElement("span");
    fullEl.className = "fps-full";
    fullEl.textContent = full;
    const shortEl = document.createElement("span");
    shortEl.className = "fps-short";
    shortEl.textContent = short;
    el.replaceChildren(fullEl, shortEl);
    el.dataset.tip = full;
}

/**
 * The room a game's name keeps beside the full counter: its 10 px spacer and about two letters and
 * the ellipsis. With less, the counter turns short instead, so the name shows cut (nr-836u).
 */
export const NAME_KEEPS_PX = 40;

/** What the counter shows: as the window's width draws it, the short counter, or nothing. */
export type FpsCounterChoice = "as-is" | "short" | "gone";

/**
 * Decides the counter from `room`, the width its slot and the game's name (with the file) share,
 * and the chip's width as drawn and as the short counter. The name is cut first; a full counter
 * that would leave the name less than NAME_KEEPS_PX turns short, giving the name that room back;
 * the name then gives way entirely, and only then does the short counter hide whole.
 */
export function fpsCounterChoice(room: number, asIsWidth: number, shortWidth: number): FpsCounterChoice {
    const isFull = asIsWidth > shortWidth;
    if (room >= asIsWidth + (isFull ? NAME_KEEPS_PX : 0)) return "as-is";
    if (room >= shortWidth) return "short";
    return "gone";
}

/** The parts of the top bar the counter shares its room with. */
export interface FpsCounterBar {
    slot: HTMLElement;
    chip: HTMLElement;
    /** The running game's title; the badge is its floor, everything after it is the name's room. */
    title: HTMLElement | null;
    badge: HTMLElement | null;
}

/**
 * Fits the chip into the room its slot and the game's name share: shown as drawn, turned short, or
 * hidden whole with no width left behind (a `display: none` class, so the name gets the room).
 * On a phone the chip is fixed outside its slot and always shows.
 */
export function fitFpsCounter(bar: FpsCounterBar, handheld: boolean): void {
    const { slot, chip, title, badge } = bar;
    chip.classList.remove("fps-short-only", "fps-gone");
    if (handheld) return;
    // The slot and the title share one width whatever the chip shows, so measure it as drawn.
    const room = slot.clientWidth + Math.max(0, (title?.clientWidth ?? 0) - (badge?.offsetWidth ?? 0));
    const asIsWidth = chip.offsetWidth;
    chip.classList.add("fps-short-only");
    const shortWidth = chip.offsetWidth;
    chip.classList.remove("fps-short-only");
    const choice = fpsCounterChoice(room, asIsWidth, shortWidth);
    if (choice === "short") chip.classList.add("fps-short-only");
    if (choice === "gone") chip.classList.add("fps-gone");
}

/**
 * Fits the chip again whenever the bar's room or the chip's text changes size, and returns the fit
 * so a redraw of the counter's text can call it too (a hidden or short chip does not resize).
 */
export function watchFpsCounterFit(bar: FpsCounterBar): () => void {
    const fit = () => fitFpsCounter(bar, document.body.classList.contains("handheld"));
    const observer = new ResizeObserver(fit);
    observer.observe(bar.slot);
    observer.observe(bar.chip);
    if (bar.title) observer.observe(bar.title);
    return fit;
}
