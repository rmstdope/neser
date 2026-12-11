// What the browser's GBA and SNES PPU viewers share at work (nr-f5at.4, nr-hhfy.4): drawing the
// core's RGBA pictures into canvases, and the read-out line under a picture. A mouse reads out what
// it points at and forgets it on leaving; a tap reads it out and keeps it until the next tap.

export function drawRgba(canvas: HTMLCanvasElement | null, rgba: Uint8Array, width: number, height: number) {
    if (!canvas) return;
    canvas.width = width;
    canvas.height = height;
    const context = canvas.getContext("2d");
    if (!context || width === 0 || rgba.length !== width * height * 4) return;
    const image = context.createImageData(width, height);
    image.data.set(rgba);
    context.putImageData(image, 0, 0);
}

/** Where a pointer is on a picture `width`×`height` drawn at whatever size the panel gives it. */
export function picturePoint(el: HTMLElement, event: MouseEvent, width: number, height: number): [number, number] {
    const rect = el.getBoundingClientRect();
    const scale = (offset: number, shown: number, size: number) =>
        Math.min(size - 1, Math.max(0, Math.floor(shown > 0 ? (offset / shown) * size : offset)));
    return [scale(event.clientX - rect.left, rect.width, width), scale(event.clientY - rect.top, rect.height, height)];
}

/**
 * Fills the read-out line from `read` while a mouse moves over `el` or a finger taps it; a mouse
 * leaving puts `none` back, a finger lifting keeps the reading. The core answers through the game
 * host, later: only the answer for the newest pointing is shown.
 */
export function readOut(panel: HTMLElement, el: HTMLElement, none: string, read: (event: MouseEvent) => Promise<string>) {
    let asked = 0;
    const show = (text: string) => {
        const line = panel.querySelector("#gppu-readout");
        if (line) line.textContent = text;
    };
    const fill = (event: Event) => {
        const ask = ++asked;
        void read(event as MouseEvent).then((text) => {
            if (ask === asked) show(text);
        });
    };
    el.addEventListener("pointermove", fill);
    el.addEventListener("pointerdown", fill);
    el.addEventListener("pointerleave", (event) => {
        if ((event as PointerEvent).pointerType !== "mouse") return;
        asked++;
        show(none);
    });
}
