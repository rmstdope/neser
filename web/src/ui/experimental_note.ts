/**
 * The note that says Nintendo 64 support is experimental (nr-yjxh.1, docs/ui/nr-yjxh-journey.html):
 * shown at the bottom of the game for five seconds, once as each Nintendo 64 game starts. It goes
 * at once when the game stops (paused, another game opened, back to the start screen) and does not
 * come back for that game; it never takes focus, being a toast.
 */

export const EXPERIMENTAL_NOTE = "Nintendo 64 support is experimental: this game runs below full frame rate.";
export const EXPERIMENTAL_NOTE_MS = 5000;

/** `show` puts a message up for a time and returns what takes it away at once. */
export function createExperimentalNote(show: (message: string, ms: number) => () => void) {
    let shown = false;
    let dismiss: (() => void) | null = null;

    function takeAway() {
        dismiss?.();
        dismiss = null;
    }

    return {
        /** A game starts: the note is owed again, and the last one's goes. */
        gameStarted() {
            takeAway();
            shown = false;
        },
        /** Each time the game's state is drawn: `playing` is a game running and not paused. */
        draw({ experimental, playing }: { experimental: boolean; playing: boolean }) {
            if (!experimental || !playing) return takeAway();
            if (shown) return;
            shown = true;
            dismiss = show(EXPERIMENTAL_NOTE, EXPERIMENTAL_NOTE_MS);
        },
    };
}
