/**
 * @vitest-environment jsdom
 */
import { describe, expect, it } from "vitest";

import { withZoomProbe } from "./zoom_probe";

/** page > main > #game-view > .game-stage > .screen-wrap > canvas, with #debugger-panel beside the stage. */
function page() {
    document.body.innerHTML = `
      <div id="app"><main id="main" class="main" style="width: 900px">
        <div id="game-view" class="game-view" style="--docked-picture-max-width: 500px">
          <div class="game-stage"><div id="screen-wrap" class="screen-wrap"><canvas id="screen" width="256" height="240" style="width: 960px"></canvas><span>keep out</span></div><div class="touch-action-area" id="pad"><i id="inner">A</i></div></div>
          <div id="debugger-panel" class="debugger-panel"><b>big</b></div>
        </div>
      </main></div>`;
    const canvas = document.getElementById("screen") as HTMLCanvasElement;
    const root = document.getElementById("game-view") as HTMLElement;
    const panel = document.getElementById("debugger-panel") as HTMLElement;
    return { canvas, root, panel };
}

describe("withZoomProbe (nr-mafw)", () => {
    it("hands run a replica canvas with the live one's backing size and style, not the live canvas", () => {
        const { canvas, root, panel } = page();
        const seen = withZoomProbe(canvas, root, panel, (probe) => probe as unknown as HTMLCanvasElement);
        expect(seen).not.toBe(canvas);
        expect(seen.getAttribute("width")).toBe("256");
        expect(seen.getAttribute("height")).toBe("240");
    });

    it("leaves the live page untouched while run resizes the replica", () => {
        const { canvas, root, panel } = page();
        const app = document.getElementById("app") as HTMLElement;
        const live = [canvas, root, panel, document.getElementById("main") as HTMLElement];
        const records: MutationRecord[] = [];
        const observer = new MutationObserver((r) => records.push(...r));
        for (const el of live) observer.observe(el, { attributes: true, childList: true, subtree: true });

        withZoomProbe(canvas, root, panel, (probe) => {
            probe.style.width = "1234px";
        });
        records.push(...observer.takeRecords());

        expect(records).toEqual([]);
        expect(canvas.style.width).toBe("960px");
        expect(app.querySelectorAll("canvas")).toHaveLength(1);
    });

    it("removes the replica when run is done, and when it throws", () => {
        const { canvas, root, panel } = page();
        const count = () => document.querySelectorAll("canvas").length;
        withZoomProbe(canvas, root, panel, () => {
            expect(count()).toBe(2);
        });
        expect(count()).toBe(1);
        expect(() => withZoomProbe(canvas, root, panel, () => { throw new Error("boom"); })).toThrow("boom");
        expect(count()).toBe(1);
    });

    it("builds the chain shallowly: no ids but the panel's, no content, the panel kept for its selectors", () => {
        const { canvas, root, panel } = page();
        withZoomProbe(canvas, root, panel, () => {
            expect(document.querySelectorAll("#screen, #game-view, #screen-wrap")).toHaveLength(3);
            const r = document.querySelector(".zoom-probe") as HTMLElement;
            expect(r).not.toBeNull();
            expect(r.style.position).toBe("fixed");
            expect(r.style.visibility).toBe("hidden");
            expect(r.querySelector(".game-view")?.getAttribute("style")).toContain("--docked-picture-max-width: 500px");
            expect(r.querySelector("span")).toBeNull();
            expect(r.querySelector(".debugger-panel b")).toBeNull();
            expect(r.querySelector(".debugger-panel")?.id).toBe("debugger-panel");
        });
    });

    it("keeps the touch pads beside the picture, whole and without ids, in their place", () => {
        const { canvas, root, panel } = page();
        withZoomProbe(canvas, root, panel, () => {
            const r = document.querySelector(".zoom-probe") as HTMLElement;
            const stage = r.querySelector(".game-stage") as HTMLElement;
            expect([...stage.children].map((c) => c.className)).toEqual(["screen-wrap", "touch-action-area"]);
            expect(stage.querySelector(".touch-action-area i")?.textContent).toBe("A");
            expect(r.querySelector("[id=pad], [id=inner]")).toBeNull();
        });
    });

    it("works without a debugger panel", () => {
        const { canvas, root } = page();
        expect(withZoomProbe(canvas, root, null, () => 7)).toBe(7);
    });
});
