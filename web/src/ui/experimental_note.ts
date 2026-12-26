/**
 * The note that says Nintendo 64 support is experimental (nr-yjxh.1, docs/ui/nr-yjxh-journey.html):
 * shown at the bottom of the game for five seconds, once as each Nintendo 64 game starts. It goes
 * at once when the game stops (paused, another game opened, back to the start screen) and does not
 * come back for that game; it never takes focus, being a toast. The words are the console's row in
 * the console table.
 */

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
        /**
         * Each time the game's state is drawn: `note` is what its console says, or null, and
         * `playing` is a game running and not paused.
         */
        draw({ note, playing }: { note: string | null; playing: boolean }) {
            if (note === null || !playing) return takeAway();
            if (shown) return;
            shown = true;
            dismiss = show(note, EXPERIMENTAL_NOTE_MS);
        },
    };
}
