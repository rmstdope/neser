import type { ZoomProbeCanvas } from "./zoom_controls";

/**
 * Runs `run` with a canvas to measure zoom steps on, without touching the page the player sees.
 *
 * Which steps fit is decided by the stylesheet (the canvas's max-width against its container, the
 * docked picture cap, the debugger column's minimum width). Measuring it on the live canvas moved
 * the picture and the debugger beside it on every call (nr-dv5, nr-b5h, nr-93jv). Instead this
 * builds a hidden replica of the canvas's ancestors up to the root's parent, each cloned without
 * its children, with the debugger panel as an empty stand-in beside the stage, and hands `run` the
 * replica's canvas. The replica is fixed, hidden and as wide as the original container, and is
 * removed again, also when `run` throws. Ids are dropped from the replica, except the panel's:
 * the stylesheet's `:has(#debugger-panel:not(.hidden))` rules need it.
 */
export function withZoomProbe<T>(
    canvas: HTMLCanvasElement,
    root: HTMLElement,
    panel: HTMLElement | null,
    run: (probe: ZoomProbeCanvas & HTMLCanvasElement) => T,
): T {
    const container = root.parentElement;
    const host = container?.parentElement;
    if (!container || !host) throw new Error("the zoom probe needs the root inside two parents");

    const shell = clone(container);
    shell.classList.add("zoom-probe");
    shell.style.position = "fixed";
    shell.style.top = "0";
    shell.style.left = "0";
    shell.style.visibility = "hidden";
    shell.style.pointerEvents = "none";
    shell.style.boxSizing = "border-box";
    shell.style.width = `${container.getBoundingClientRect().width}px`;

    // Down from the root to the canvas, each level holding only the one below it.
    let below: HTMLElement = clone(canvas);
    for (let el = canvas.parentElement; el && el !== container; el = el.parentElement) {
        const level = clone(el);
        level.appendChild(below);
        below = level;
        if (el === root && panel && root.contains(panel)) level.appendChild(clone(panel, true));
    }
    shell.appendChild(below);

    host.appendChild(shell);
    try {
        return run(below.querySelector("canvas") as ZoomProbeCanvas & HTMLCanvasElement);
    } finally {
        shell.remove();
    }
}

function clone(el: HTMLElement, keepId = false): HTMLElement {
    const copy = el.cloneNode(false) as HTMLElement;
    if (!keepId) copy.removeAttribute("id");
    return copy;
}
