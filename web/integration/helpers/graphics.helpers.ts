import type { Page } from "@playwright/test";

/**
 * Makes the page's browser answer as one that draws with a graphics card, which the headless
 * SwiftShader browser of the tests does not. Call before the app is opened.
 */
export async function pretendGraphicsCard(page: Page): Promise<void> {
    await page.addInitScript(() => {
        const getContext = HTMLCanvasElement.prototype.getContext as (...args: unknown[]) => unknown;
        HTMLCanvasElement.prototype.getContext = function (this: HTMLCanvasElement, type: string, attributes?: object) {
            return getContext.call(this, type, { ...attributes, failIfMajorPerformanceCaveat: false });
        } as typeof HTMLCanvasElement.prototype.getContext;
        const getParameter = WebGLRenderingContext.prototype.getParameter;
        WebGLRenderingContext.prototype.getParameter = function (name: number) {
            const UNMASKED_RENDERER_WEBGL = 0x9246;
            return name === UNMASKED_RENDERER_WEBGL ? "Apple GPU" : getParameter.call(this, name);
        };
    });
}
