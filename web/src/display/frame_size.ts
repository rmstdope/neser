/** A core whose frame size can change from one frame to the next (the SNES in hi-res and interlace, the N64 at high resolution). */
export interface FrameSizeSource {
    frame_width?(): number;
    frame_height?(): number;
}

/** The size the next frame has when it differs from `current`, else null. */
export function frameSizeChange(
    current: { width: number; height: number },
    core: FrameSizeSource,
): { width: number; height: number } | null {
    if (!core.frame_width || !core.frame_height) return null;
    const width = core.frame_width();
    const height = core.frame_height();
    return width === current.width && height === current.height ? null : { width, height };
}

/**
 * Whether a console's frame can change size under the same screen: the SNES (512x448 in hi-res and
 * interlace) and the N64 (640x480 at high resolution, nr-w1pc). The texture follows the frame; the
 * canvas, its shape and the zoom stay on the console's own lines.
 */
export function followsFrameSize(kind: string | undefined): boolean {
    return kind === "snes" || kind === "n64";
}
