/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";
import { debuggerHeaderHtml, isPressOfDebuggerButton, isPressOfDebuggerClose } from "./debugger_header";

function drawn(): HTMLElement {
    const root = document.createElement("div");
    root.innerHTML = debuggerHeaderHtml();
    return root;
}

describe("the debugger panel's header row", () => {
    it("reads Debugger, with a × whose tooltip and accessible name are Close debugger", () => {
        const header = drawn().firstElementChild!;
        expect(header.className).toBe("dbg-header");
        expect(header.querySelector(".dbg-header-title")!.textContent).toBe("Debugger");
        const close = header.querySelector<HTMLButtonElement>("button#dbg-close")!;
        expect(close.type).toBe("button");
        expect(close.textContent).toBe("×");
        expect(close.title).toBe("Close debugger");
        expect(close.getAttribute("aria-label")).toBe("Close debugger");
        // The title is on the left, the × after it.
        expect(header.lastElementChild).toBe(close);
    });

    it.each(["Space", "Enter", "NumpadEnter"])("takes %s on the × as a press of it", (code) => {
        const close = drawn().querySelector("#dbg-close");
        expect(isPressOfDebuggerClose({ code, target: close })).toBe(true);
    });

    it("leaves every other key, and every other target, to the page", () => {
        const root = drawn();
        const close = root.querySelector("#dbg-close");
        expect(isPressOfDebuggerClose({ code: "F5", target: close })).toBe(false);
        expect(isPressOfDebuggerClose({ code: "Space", target: root })).toBe(false);
        expect(isPressOfDebuggerClose({ code: "Space", target: null })).toBe(false);
    });
});

describe("a press of a debugger panel button", () => {
    function panel(): HTMLElement {
        const root = document.createElement("div");
        root.id = "debugger-panel";
        root.innerHTML = `<button id="step"><span id="label">Step</span></button><div id="code"></div>`;
        document.body.replaceChildren(root);
        return root;
    }

    it.each(["Space", "Enter", "NumpadEnter"])("takes %s on a button in the panel as the button's", (code) => {
        const button = panel().querySelector("#step");
        expect(isPressOfDebuggerButton({ code, target: button })).toBe(true);
    });

    it("leaves other keys, other targets and buttons outside the panel to the game", () => {
        const root = panel();
        const outside = document.createElement("button");
        document.body.append(outside);
        expect(isPressOfDebuggerButton({ code: "ArrowRight", target: root.querySelector("#step") })).toBe(false);
        expect(isPressOfDebuggerButton({ code: "Enter", target: root.querySelector("#code") })).toBe(false);
        expect(isPressOfDebuggerButton({ code: "Enter", target: outside })).toBe(false);
        expect(isPressOfDebuggerButton({ code: "Enter", target: null })).toBe(false);
    });
});
