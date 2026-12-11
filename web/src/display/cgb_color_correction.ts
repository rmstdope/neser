import { CONSOLES, type ConsoleKind } from "../console/consoles";

/**
 * The Colors button is shown only while a game is running whose colours can
 * be corrected: on the Game Boy core, Game Boy Color games and black-and-white
 * games the Game Boy Color colourises; and every Game Boy Advance game. Paused,
 * it keeps its place in the control bar and the app disables it, because no new
 * frame would be drawn and a press must change the picture at once.
 */
export function cgbColorButtonVisible(state: {
    kind: ConsoleKind | null;
    isColor: boolean;
    running: boolean;
    paused: boolean;
}): boolean {
    const correction = state.kind === null ? "never" : CONSOLES[state.kind].colorCorrection;
    const correctable = correction === "always" || (correction === "color-only" && state.isColor);
    return correctable && state.running;
}

/** The running Game Boy game's colour correction, as the game host offers it (nr-99pa.9.6). */
export interface CgbColorCore {
    /** Whether it is on, as the host's facts last said. */
    colorCorrection(): boolean;
    /** Turns it on or off; answers its state in the words of its corner message (the button label). */
    setColorCorrection(enabled: boolean): Promise<string>;
}

/**
 * The page's one colour-correction choice, shared by F8 and the Colors button.
 * It lives for the page (each load starts at Raw) and is handed to every new
 * Game Boy instance, so a choice carries on to the next game. The running
 * game is the truth; the words shown are always the core's.
 */
export function createCgbColorControl(view: { refreshButton(): void; showMessage(message: string): void }) {
    let enabled = false;
    return {
        enabled: (): boolean => enabled,
        /** The Colors button: switch the running game, then relabel and show the core's message. */
        async click(core: CgbColorCore): Promise<void> {
            enabled = !core.colorCorrection();
            const label = await core.setColorCorrection(enabled);
            view.refreshButton();
            view.showMessage(label);
        },
        /** Remember the running game's state (F8 may have changed it) for the next game. */
        follow(on: boolean): void {
            enabled = on;
        }
    };
}
