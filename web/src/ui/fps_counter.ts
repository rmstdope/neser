// The speed counter in the top bar (nr-mykq): the full counter in a wide window, the short "60 fps"
// with the full one as its hint below about 1000 px (main.css switches which shows), and the
// phone's own small chip.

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
 * Shows the chip only when its slot has room for all of it. The slot gives way after the game's
 * name (main.css), so once the name is gone the counter hides whole rather than being cut or
 * painting over the name. On a phone the chip is fixed outside its slot and always shows.
 */
export function fitFpsCounter(slot: HTMLElement, chip: HTMLElement, handheld: boolean): void {
    chip.style.visibility = !handheld && slot.clientWidth < chip.offsetWidth ? "hidden" : "";
}

/** Fits the chip again whenever its slot or its own text changes size. Hidden, it keeps its width. */
export function watchFpsCounterFit(slot: HTMLElement, chip: HTMLElement): void {
    const fit = () => fitFpsCounter(slot, chip, document.body.classList.contains("handheld"));
    const observer = new ResizeObserver(fit);
    observer.observe(slot);
    observer.observe(chip);
}
