import { describe, expect, it, vi } from "vitest";
import { drawsWithGraphicsCard } from "./graphics_card";

const UNMASKED = 0x9246;
const PLAIN = 0x1f01;

/** A canvas whose WebGL names `renderer`, and refuses a context with a caveat when `caveat`. */
function canvasNaming(renderer: string | null, { caveat = false, debugInfo = true } = {}) {
    const loseContext = vi.fn();
    const gl = {
        RENDERER: PLAIN,
        getExtension: (name: string) => {
            if (name === "WEBGL_lose_context") return { loseContext };
            if (name === "WEBGL_debug_renderer_info" && debugInfo) return { UNMASKED_RENDERER_WEBGL: UNMASKED };
            return null;
        },
        getParameter: (name: number) => (name === (debugInfo ? UNMASKED : PLAIN) ? renderer : "WebKit WebGL")
    };
    const getContext = vi.fn((_type: string, attributes?: WebGLContextAttributes) =>
        caveat && attributes?.failIfMajorPerformanceCaveat ? null : gl
    );
    return { make: () => ({ getContext }) as unknown as HTMLCanvasElement, loseContext };
}

describe("drawsWithGraphicsCard", () => {
    it.each([
        "ANGLE (Apple, ANGLE Metal Renderer: Apple M2, Unspecified Version)",
        "ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)",
        "Apple GPU",
        "Apple M1, or similar"
    ])("Given the renderer %s, Then there is a graphics card", (renderer) => {
        expect(drawsWithGraphicsCard(canvasNaming(renderer).make)).toBe(true);
    });

    it.each([
        "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)",
        "llvmpipe (LLVM 15.0.7, 256 bits)",
        "llvmpipe, or similar",
        "softpipe",
        "Mesa swrast",
        "ANGLE (Microsoft, Microsoft Basic Render Driver (0x0000008C) Direct3D11 vs_5_0 ps_5_0, D3D11)",
        "Apple Software Renderer",
        "GDI Generic"
    ])("Given the software renderer %s, Then there is none", (renderer) => {
        expect(drawsWithGraphicsCard(canvasNaming(renderer).make)).toBe(false);
    });

    it.each(["Mozilla", "WebKit WebGL", "", null])("Given a renderer named only %s, Then it is unsure, so there is none", (renderer) => {
        expect(drawsWithGraphicsCard(canvasNaming(renderer).make)).toBe(false);
    });

    it("Given no debug extension, Then the plain renderer name decides", () => {
        expect(drawsWithGraphicsCard(canvasNaming("Radeon R9 200 Series, or similar", { debugInfo: false }).make)).toBe(true);
    });

    it("Given the browser only draws with a major performance caveat, Then there is none", () => {
        expect(drawsWithGraphicsCard(canvasNaming("Apple GPU", { caveat: true }).make)).toBe(false);
    });

    it("Given no WebGL, or one that throws, Then there is none", () => {
        expect(drawsWithGraphicsCard(() => ({ getContext: () => null }) as unknown as HTMLCanvasElement)).toBe(false);
        expect(
            drawsWithGraphicsCard(() => {
                throw new Error("blocked");
            })
        ).toBe(false);
    });

    it("Given the look is picked, Then the context used to ask is given back", () => {
        const canvas = canvasNaming("Apple GPU");
        drawsWithGraphicsCard(canvas.make);
        expect(canvas.loseContext).toHaveBeenCalledOnce();
    });

    it("Given reading the renderer throws, Then there is none and the context is still given back", () => {
        const loseContext = vi.fn();
        const gl = {
            getExtension: (name: string) => (name === "WEBGL_lose_context" ? { loseContext } : null),
            getParameter: () => {
                throw new Error("blocked");
            }
        };
        expect(drawsWithGraphicsCard(() => ({ getContext: () => gl }) as unknown as HTMLCanvasElement)).toBe(false);
        expect(loseContext).toHaveBeenCalledOnce();
    });
});
