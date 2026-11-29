import { Page } from "@playwright/test";

type ToastWindow = Window & { __neserToastsShown?: string[] };

/**
 * Records the text of every toast the page shows from its next navigation on, so a test can
 * assert that a note was shown even when a slow runner looks only after its 3 s are up (nr-0s6r).
 * Call it before `page.goto`.
 */
export async function recordToasts(page: Page): Promise<void> {
    await page.addInitScript(() => {
        const shown: string[] = [];
        (window as ToastWindow).__neserToastsShown = shown;
        new MutationObserver((records) => {
            for (const record of records) {
                for (const node of record.addedNodes) {
                    if (node instanceof HTMLElement && node.classList.contains("neser-toast")) {
                        shown.push(node.textContent ?? "");
                    }
                }
            }
        })
            // The document itself: an init script runs before the parser has made <html>.
            .observe(document, { childList: true, subtree: true });
    });
}

/** The text of every toast shown since `recordToasts`, oldest first. */
export function toastsShown(page: Page): Promise<string[]> {
    return page.evaluate(() => (window as ToastWindow).__neserToastsShown ?? []);
}
