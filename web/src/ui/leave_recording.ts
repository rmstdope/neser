/**
 * The window that asks what to do with a recording before another game opens (nr-3cgc; the agreed
 * design is docs/ui/nr-3cgc-states.html). Its markup is the static `#leave-recording` dialog in
 * index.html; this module only fills its line and turns the player's press into an answer. Pausing
 * the game and acting on the answer are the app's.
 */

/** What the player chose: save the run and open the game, throw it away and open, or stay. */
export type LeaveChoice = "save" | "discard" | "keep";

/** The window's one line, naming the games by their top-bar titles. */
export function leaveRecordingLine(newGame: string, recordedGame: string): string {
    return `Opening ${newGame} ends the recording of ${recordedGame}.`;
}

export type LeaveRecordingElements = {
    dialog: HTMLDialogElement;
    line: HTMLElement;
    saveButton: HTMLButtonElement;
    discardButton: HTMLButtonElement;
    keepButton: HTMLButtonElement;
};

export function createLeaveRecording(el: LeaveRecordingElements) {
    /** The open question's answer, or null while the window is closed. */
    let answer: ((choice: LeaveChoice) => void) | null = null;

    function settle(choice: LeaveChoice) {
        if (!answer) return;
        const resolve = answer;
        answer = null;
        if (el.dialog.open) el.dialog.close();
        resolve(choice);
    }

    el.saveButton.addEventListener("click", () => settle("save"));
    el.discardButton.addEventListener("click", () => settle("discard"));
    el.keepButton.addEventListener("click", () => settle("keep"));
    // Escape means Keep recording.
    el.dialog.addEventListener("cancel", (event) => {
        event.preventDefault();
        settle("keep");
    });

    /** Opens the window for `newGame` over the recording of `recordedGame`, and resolves with the choice. */
    function ask(newGame: string, recordedGame: string): Promise<LeaveChoice> {
        el.line.textContent = leaveRecordingLine(newGame, recordedGame);
        const asked = new Promise<LeaveChoice>((resolve) => (answer = resolve));
        el.dialog.showModal();
        el.saveButton.focus();
        return asked;
    }

    return { ask, isOpen: () => answer !== null };
}
