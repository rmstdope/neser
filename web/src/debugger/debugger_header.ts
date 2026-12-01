/**
 * The debugger panel's header row (nr-fqll): "Debugger" and a × that closes the panel, the same on
 * the NES, Game Boy, GBA and SNES panels and shown whether or not the top bar has the bug button. Each
 * panel's builder puts it first; the page listens for its click on the panel.
 */

export const DEBUGGER_CLOSE_ID = "dbg-close";

const CLOSE_WORDS = "Close debugger";

export function debuggerHeaderHtml(): string {
    return (
        `<div class="dbg-header">` +
        `<span class="dbg-header-title">Debugger</span>` +
        `<button type="button" class="dbg-btn" id="${DEBUGGER_CLOSE_ID}" title="${CLOSE_WORDS}" aria-label="${CLOSE_WORDS}">×</button>` +
        `</div>`
    );
}

const PRESS_KEYS = ["Enter", "NumpadEnter", "Space"];

/**
 * Whether this key press is the focused ×'s own. The page leaves it alone, or Space would pause the
 * game instead of pressing the button.
 */
export function isPressOfDebuggerClose(event: { code: string; target: EventTarget | null }): boolean {
    return PRESS_KEYS.includes(event.code) && event.target instanceof Element && event.target.id === DEBUGGER_CLOSE_ID;
}

/**
 * Whether this key press is a focused panel button's own (nr-s1it): while the debugger holds the
 * game, Enter and Space press the button and are no key of the game's.
 */
export function isPressOfDebuggerButton(event: { code: string; target: EventTarget | null }): boolean {
    return (
        PRESS_KEYS.includes(event.code) &&
        event.target instanceof Element &&
        event.target.closest("#debugger-panel button") !== null
    );
}
