/** A core whose frame size can change from one frame to the next (the SNES, in hi-res and interlace). */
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
