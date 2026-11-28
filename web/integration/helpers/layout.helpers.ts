import { expect, type Locator, type Page } from "@playwright/test";

/** The box's centre is the window's centre, to within a pixel of rounding either way (nr-7l3c). */
export async function expectCentred(page: Page, box: Locator) {
    const viewport = page.viewportSize()!;
    await expect
        .poll(
            async () => {
                const b = (await box.boundingBox())!;
                const off = (start: number, length: number, window: number) => Math.abs(start + length / 2 - window / 2);
                return Math.max(off(b.x, b.width, viewport.width), off(b.y, b.height, viewport.height));
            },
            { message: "distance in pixels from the window's centre" }
        )
        .toBeLessThanOrEqual(1);
}
