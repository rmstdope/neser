/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";
import { readOut } from "./ppu_viewer_canvas";

/** An answer the test gives when it chooses, as the game host answers later. */
function later() {
    let give!: (text: string) => void;
    const answer = new Promise<string>((resolve) => (give = resolve));
    return { answer, give };
}

function pointer(type: string, pointerType = "mouse"): Event {
    const event = new Event(type);
    Object.defineProperty(event, "pointerType", { value: pointerType });
    return event;
}

describe("a PPU viewer's read-out line", () => {
    function setUp() {
        document.body.innerHTML = `<div id="panel"><canvas id="pic"></canvas><span id="gppu-readout"></span></div>`;
        const panel = document.getElementById("panel")!;
        const pic = document.getElementById("pic")!;
        const line = () => panel.querySelector("#gppu-readout")!.textContent;
        return { panel, pic, line };
    }

    it("shows the core's answer once it comes", async () => {
        const { panel, pic, line } = setUp();
        const first = later();
        readOut(panel, pic, "none", () => first.answer);
        pic.dispatchEvent(pointer("pointermove"));
        first.give("Tile 3");
        await first.answer;
        await Promise.resolve();
        expect(line()).toBe("Tile 3");
    });

    it("drops an answer for a place the pointer has already moved on from", async () => {
        const { panel, pic, line } = setUp();
        const answers = [later(), later()];
        let asked = 0;
        readOut(panel, pic, "none", () => answers[asked++].answer);
        pic.dispatchEvent(pointer("pointermove"));
        pic.dispatchEvent(pointer("pointermove"));
        answers[1].give("Tile 2");
        answers[0].give("Tile 1");
        await Promise.all(answers.map((a) => a.answer));
        await Promise.resolve();
        expect(line()).toBe("Tile 2");
    });

    it("drops an answer that comes after a mouse has left", async () => {
        const { panel, pic, line } = setUp();
        const answer = later();
        readOut(panel, pic, "none", () => answer.answer);
        pic.dispatchEvent(pointer("pointermove"));
        pic.dispatchEvent(pointer("pointerleave"));
        answer.give("Tile 1");
        await answer.answer;
        await Promise.resolve();
        expect(line()).toBe("none");
    });
});
