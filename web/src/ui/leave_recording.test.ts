/**
 * @vitest-environment jsdom
 */
import { beforeEach, describe, expect, it } from "vitest";

import indexHtml from "../../index.html?raw";
import { createLeaveRecording, leaveRecordingLine, type LeaveRecordingElements } from "./leave_recording";

function loadMarkup() {
    document.documentElement.innerHTML = new DOMParser().parseFromString(indexHtml, "text/html").documentElement.innerHTML;
    const dialog = document.getElementById("leave-recording") as HTMLDialogElement;
    // jsdom's <dialog> may lack the modal API; give it the minimal behaviour the code uses.
    if (typeof dialog.showModal !== "function" || typeof dialog.close !== "function") {
        dialog.showModal = function () {
            this.setAttribute("open", "");
        };
        dialog.close = function () {
            if (!this.hasAttribute("open")) return;
            this.removeAttribute("open");
            this.dispatchEvent(new Event("close"));
        };
    }
}

function elements(): LeaveRecordingElements {
    return {
        dialog: document.getElementById("leave-recording") as HTMLDialogElement,
        line: document.getElementById("leave-recording-line")!,
        saveButton: document.getElementById("leave-recording-save") as HTMLButtonElement,
        discardButton: document.getElementById("leave-recording-discard") as HTMLButtonElement,
        keepButton: document.getElementById("leave-recording-keep") as HTMLButtonElement,
    };
}

const flush = () => new Promise((r) => setTimeout(r, 0));

describe("leaveRecordingLine", () => {
    it("names the game being opened and the one being recorded, as agreed", () => {
        expect(leaveRecordingLine("Tetris", "which")).toBe("Opening Tetris ends the recording of which.");
    });
});

describe("the leave-recording window (nr-3cgc)", () => {
    beforeEach(loadMarkup);

    it("carries the agreed heading and its three buttons in the agreed order and kinds", () => {
        const dialog = elements().dialog;
        expect(dialog.querySelector("h3")?.textContent).toBe("You're recording a run");
        const buttons = [...dialog.querySelectorAll("button")];
        expect(buttons.map((b) => b.textContent)).toEqual(["Save and open", "Throw away and open", "Keep recording"]);
        expect(buttons[0].classList.contains("btn-primary")).toBe(true);
        expect(buttons[1].classList.contains("btn-outline")).toBe(true);
        expect(buttons[1].classList.contains("btn-error")).toBe(true);
        expect(buttons[2].classList.contains("btn")).toBe(true);
        expect(["btn-primary", "btn-outline", "btn-error"].some((c) => buttons[2].classList.contains(c))).toBe(false);
        expect(dialog.hasAttribute("open")).toBe(false);
    });

    it("opens with both games named and the keyboard on Save and open", () => {
        const el = elements();
        const window = createLeaveRecording(el);
        void window.ask("Tetris", "which");
        expect(el.dialog.hasAttribute("open")).toBe(true);
        expect(window.isOpen()).toBe(true);
        expect(el.line.textContent).toBe("Opening Tetris ends the recording of which.");
        expect(document.activeElement).toBe(el.saveButton);
    });

    it.each([
        ["saveButton", "save"],
        ["discardButton", "discard"],
        ["keepButton", "keep"],
    ] as const)("resolves %s as %s and closes", async (button, choice) => {
        const el = elements();
        const window = createLeaveRecording(el);
        const answer = window.ask("Tetris", "which");
        el[button].click();
        await expect(answer).resolves.toBe(choice);
        expect(el.dialog.hasAttribute("open")).toBe(false);
        expect(window.isOpen()).toBe(false);
    });

    it("takes Escape as Keep recording", async () => {
        const el = elements();
        const window = createLeaveRecording(el);
        const answer = window.ask("Tetris", "which");
        const cancel = new Event("cancel", { cancelable: true });
        el.dialog.dispatchEvent(cancel);
        await expect(answer).resolves.toBe("keep");
        expect(cancel.defaultPrevented).toBe(true);
        expect(el.dialog.hasAttribute("open")).toBe(false);
    });

    it("answers once: a later click neither reopens nor changes the answer, and the next ask is fresh", async () => {
        const el = elements();
        const window = createLeaveRecording(el);
        const first = window.ask("Tetris", "which");
        el.keepButton.click();
        el.saveButton.click();
        await flush();
        await expect(first).resolves.toBe("keep");
        expect(el.dialog.hasAttribute("open")).toBe(false);

        const second = window.ask("Zelda", "which");
        expect(el.line.textContent).toBe("Opening Zelda ends the recording of which.");
        el.discardButton.click();
        await expect(second).resolves.toBe("discard");
    });
});
