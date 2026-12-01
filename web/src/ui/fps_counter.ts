// The speed counter in the top bar (nr-mykq): the full counter in a wide window, the short "60 fps"
// with the full one as its hint below about 1000 px (main.css switches which shows), and the
// phone's own small chip. fitFpsCounter shares the desktop bar's room between the counter and the
// game's name (nr-r9fl): the name is cut down to four letters and "…", then the counter turns short
// or hides, and only then does the name go whole, its words moving to the system badge's hint.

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

/** The letters a cut name keeps before its ellipsis (nr-r9fl). */
const NAME_KEEPS_LETTERS = 4;

/**
 * The shortest cut of a name the bar shows: up to its fourth letter, spaces not counted, and the
 * ellipsis. A name with no more than that is its own shortest.
 */
export function nameMinText(name: string): string {
    const characters = [...name];
    let letters = 0;
    for (const [index, character] of characters.entries()) {
        if (character.trim() !== "") letters++;
        if (letters === NAME_KEEPS_LETTERS) {
            return index === characters.length - 1 ? name : `${characters.slice(0, index + 1).join("")}…`;
        }
    }
    return name;
}

/** What the counter shows: as the window's width draws it, the short counter, or nothing. */
export type FpsCounterChoice = "as-is" | "short" | "gone";

/**
 * Decides the counter from `room`, the width its slot and the game's name (with the file) share,
 * the chip's width as drawn and as the short counter, and `nameMin`, the width of the shortest name
 * shown (0 with no name). The counter shows only beside that much of the name, the short one where
 * the full one does not fit, and never in the room of a name that has gone (room < nameMin).
 */
export function fpsCounterChoice(room: number, asIsWidth: number, shortWidth: number, nameMin: number): FpsCounterChoice {
    if (room >= asIsWidth + nameMin) return "as-is";
    if (room >= shortWidth + nameMin) return "short";
    return "gone";
}

/** The parts of the top bar the counter shares its room with. */
export interface FpsCounterBar {
    slot: HTMLElement;
    chip: HTMLElement;
    /** The running game's title; the badge is its floor, everything after it is the name's room. */
    title: HTMLElement | null;
    badge: HTMLElement | null;
    name: HTMLElement | null;
    /** The width the name's element would take showing `shown`; measured in the page by default. */
    measureName?: (name: HTMLElement, shown: string) => number;
}

/** Measures a text as the name draws it, its spacer included, with a hidden copy of the element. */
function measureNameInPage(name: HTMLElement, shown: string): number {
    const probe = document.createElement("span");
    probe.className = name.className;
    probe.style.cssText = "position:absolute;visibility:hidden;width:max-content";
    probe.textContent = shown;
    name.parentElement!.append(probe);
    const width = probe.getBoundingClientRect().width;
    probe.remove();
    return width;
}

/** The width the shortest shown name needs: its four-letter cut, or the whole name if narrower. */
function nameMinWidth({ title, name, measureName = measureNameInPage }: FpsCounterBar): number {
    const text = name?.textContent ?? "";
    if (!name || !text || title?.classList.contains("hidden")) return 0;
    return Math.min(measureName(name, text), measureName(name, nameMinText(text)));
}

/**
 * Fits the name and the chip into the room the chip's slot and the game's title share: the chip
 * shown as drawn, turned short, or hidden whole with no width left behind (a `display: none`
 * class, so the name gets the room), and the name hidden from view, its words the badge's hint,
 * when not even its shortest cut fits. On a phone the name keeps its own shrinking and the chip,
 * fixed outside its slot, always shows.
 */
export function fitFpsCounter(bar: FpsCounterBar, handheld: boolean): void {
    const { slot, chip, title, badge, name } = bar;
    chip.classList.remove("fps-short-only", "fps-gone");
    title?.classList.remove("name-gone");
    badge?.removeAttribute("data-tip");
    if (handheld) return;
    const widthOf = (el: HTMLElement | null) => el?.getBoundingClientRect().width ?? 0;
    // The slot and the title share one width whatever the chip shows, so measure it as drawn.
    const room = widthOf(slot) + Math.max(0, widthOf(title) - widthOf(badge));
    const nameMin = nameMinWidth(bar);
    const asIsWidth = widthOf(chip);
    chip.classList.add("fps-short-only");
    const shortWidth = widthOf(chip);
    chip.classList.remove("fps-short-only");
    const choice = fpsCounterChoice(room, asIsWidth, shortWidth, nameMin);
    if (choice === "short") chip.classList.add("fps-short-only");
    if (choice === "gone") chip.classList.add("fps-gone");
    if (room < nameMin) {
        title?.classList.add("name-gone");
        if (badge) badge.dataset.tip = name!.textContent!;
    }
}

/**
 * Fits the bar again whenever its room, the chip's text or the game's name changes, and returns the
 * fit so a redraw of the counter's text can call it too (a hidden or short chip does not resize).
 */
export function watchFpsCounterFit(bar: FpsCounterBar): () => void {
    const fit = () => fitFpsCounter(bar, document.body.classList.contains("handheld"));
    const observer = new ResizeObserver(fit);
    observer.observe(bar.slot);
    observer.observe(bar.chip);
    if (bar.title) observer.observe(bar.title);
    // Another game's name can need another room while nothing changes size.
    if (bar.name) new MutationObserver(fit).observe(bar.name, { childList: true, characterData: true, subtree: true });
    // The name is measured in its font, which can arrive after the first fit.
    void document.fonts?.ready.then(fit);
    return fit;
}
