/** Renderers that draw on the processor, by the names WebGL reports for them. */
const SOFTWARE_RENDERERS = /swiftshader|llvmpipe|softpipe|swrast|software|basic render|gdi generic/i;

/** What a browser answers when it keeps the renderer to itself. */
const WITHHELD_NAMES = ["", "mozilla", "webkit webgl"];

/**
 * Whether this browser draws with a graphics card. `false` whenever that cannot be told (no
 * WebGL, or a browser that withholds the renderer's name): the release news then takes the look
 * that costs nothing to draw in software.
 */
export function drawsWithGraphicsCard(makeCanvas: () => HTMLCanvasElement = () => document.createElement("canvas")): boolean {
    try {
        const gl = makeCanvas().getContext("webgl", { failIfMajorPerformanceCaveat: true });
        if (!gl) return false;
        try {
            const info = gl.getExtension("WEBGL_debug_renderer_info");
            const name = String(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER) ?? "");
            return !WITHHELD_NAMES.includes(name.toLowerCase()) && !SOFTWARE_RENDERERS.test(name);
        } finally {
            // A page may hold only a few WebGL contexts, so this one is given back at once.
            gl.getExtension("WEBGL_lose_context")?.loseContext();
        }
    } catch {
        return false;
    }
}
