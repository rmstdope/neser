/**
 * @vitest-environment jsdom
 */
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { describe, expect, it, vi } from "vitest";

import { CONSOLE_KINDS, type ConsoleKind } from "../console/consoles";
import { appendConsoleButtons } from "./console_buttons";
import { filterLibrary, groupLibrary, NEWS_TEXT, renderLibrary, renderNews } from "./library";

const kindFor = (name: string): ConsoleKind | null =>
    ({ nes: "nes", gb: "gb", gbc: "gb", gba: "gba", sfc: "snes", z64: "n64" } as Record<string, ConsoleKind>)[name.split(".").pop()!] ?? null;

const entries = [
    { path: "automated_tests/blargg_apu/02.len_table.nes", url: "u/2" },
    { path: "automated_tests/blargg_apu/01.len_ctr.nes", url: "u/1" },
    { path: "gb/acid/cgb-acid2.gbc", url: "u/3" },
    { path: "gb/acid/dmg-acid2.gb", url: "u/4" },
    { path: "gba/arm.gba", url: "u/5" },
    { path: "top.sfc", url: "u/6" },
];

describe("groupLibrary", () => {
    it("Given the bundled ROMs, When grouped, Then each folder lists its games by name with their system", () => {
        const groups = groupLibrary(entries, kindFor);
        expect(groups.map((g) => g.folder)).toEqual(["", "automated_tests/blargg_apu", "gb/acid", "gba"]);
        expect(groups[1].roms).toEqual([
            { title: "01.len_ctr", file: "01.len_ctr.nes", path: "automated_tests/blargg_apu/01.len_ctr.nes", url: "u/1", kind: "nes", system: "NES" },
            { title: "02.len_table", file: "02.len_table.nes", path: "automated_tests/blargg_apu/02.len_table.nes", url: "u/2", kind: "nes", system: "NES" },
        ]);
        expect(groups[2].roms.map((r) => r.system)).toEqual(["GBC", "GB"]);
    });

    it("Given a file whose system is unknown, When grouped, Then it is left out", () => {
        expect(groupLibrary([{ path: "x/readme.txt", url: "u" }], kindFor)).toEqual([]);
    });
});

describe("filterLibrary", () => {
    const groups = groupLibrary(entries, kindFor);
    const titles = (gs: ReturnType<typeof filterLibrary>) => gs.flatMap((g) => g.roms.map((r) => r.title));

    it("Given a search, When filtering, Then games whose name or folder match it remain, ignoring case", () => {
        expect(titles(filterLibrary(groups, { query: "LEN_C", system: "all" }))).toEqual(["01.len_ctr"]);
        expect(titles(filterLibrary(groups, { query: "acid", system: "all" }))).toEqual(["cgb-acid2", "dmg-acid2"]);
    });

    it("Given a system, When filtering, Then only its games remain, and GB includes Game Boy Color games", () => {
        expect(titles(filterLibrary(groups, { query: "", system: "gb" }))).toEqual(["cgb-acid2", "dmg-acid2"]);
        expect(titles(filterLibrary(groups, { query: "", system: "snes" }))).toEqual(["top"]);
    });

    it("Given nothing matches, When filtering, Then no empty folders remain", () => {
        expect(filterLibrary(groups, { query: "zzz", system: "all" })).toEqual([]);
    });
});

describe("a Nintendo 64 game in the browser (nr-yjxh.1)", () => {
    const n64 = groupLibrary([{ path: "n64/Mario.z64", url: "u/7" }, ...entries], kindFor);

    it("is filtered to by the N64 chip", () => {
        const titles = filterLibrary(n64, { query: "", system: "n64" }).flatMap((g) => g.roms.map((r) => r.title));
        expect(titles).toEqual(["Mario"]);
    });

    it("has a card whose badge says N64 and which names the Nintendo 64 in words", () => {
        const list = document.createElement("div");
        renderLibrary(list, filterLibrary(n64, { query: "", system: "n64" }), "", "n64", () => {});
        const badge = list.querySelector<HTMLElement>(".sys-badge")!;
        expect(badge.textContent).toBe("N64");
        expect(list.querySelector(".library-item-console")!.textContent).toBe("Nintendo 64");
    });

    it("has its chip after SNES and its words on the start screen, exactly as agreed", () => {
        const html = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../index.html"), "utf8");
        const chips = document.createElement("div");
        appendConsoleButtons(chips, "system", CONSOLE_KINDS);
        expect([...chips.querySelectorAll("button")].map((b) => b.textContent)).toEqual(["NES", "GB", "GBA", "SNES", "N64"]);
        expect(html).toContain(
            "NES, Famicom, Game Boy, Game Boy Color, Game Boy Advance, Super Nintendo and Nintendo 64 files. Nothing leaves your browser."
        );
    });
});

describe("renderLibrary", () => {
    it("Given groups, When rendered, Then each folder is a heading over one button per game, and pressing one picks it", () => {
        const list = document.createElement("div");
        const onPick = vi.fn();
        renderLibrary(list, groupLibrary(entries.slice(0, 2), kindFor), "", "all", onPick);
        expect(list.querySelector(".library-group-title")!.textContent).toBe("automated_tests/blargg_apu");
        const items = [...list.querySelectorAll<HTMLButtonElement>("button.library-item")];
        expect(items.map((b) => b.querySelector(".library-item-name")!.textContent)).toEqual(["01.len_ctr", "02.len_table"]);
        expect(items[0].querySelector(".sys-badge")!.textContent).toBe("NES");
        items[1].click();
        expect(onPick).toHaveBeenCalledWith(expect.objectContaining({ url: "u/2", file: "02.len_table.nes" }));
    });

    it("Given no match for a search, When rendered, Then it says so in words", () => {
        const list = document.createElement("div");
        renderLibrary(list, [], "zzz", "all", () => {});
        expect(list.textContent).toBe("No test ROMs match “zzz”.");
    });

    it("Given All and no search, When nothing matches, Then the line is unchanged", () => {
        const list = document.createElement("div");
        renderLibrary(list, [], "  ", "all", () => {});
        expect(list.textContent).toBe("No test ROMs are bundled with this build.");
    });

    it.each([["nes", "NES"], ["gb", "GB"], ["gba", "GBA"], ["snes", "SNES"], ["n64", "N64"]] as const)(
        "Given the %s button and no search, When nothing matches, Then the line names that console by the button's word",
        (system, word) => {
            const list = document.createElement("div");
            renderLibrary(list, [], "", system, () => {});
            expect(list.textContent).toBe(`No ${word} test ROMs are bundled with this build.`);
            expect(list.querySelector("p.library-empty")).not.toBeNull();
        }
    );

    it("Given a console button and a search, When nothing matches, Then the line names the console and the trimmed search", () => {
        const list = document.createElement("div");
        renderLibrary(list, [], "  mario ", "n64", () => {});
        expect(list.textContent).toBe("No N64 test ROMs match “mario”.");
    });
});

describe("renderNews", () => {
    it("Given the page's news, When drawn, Then it says Nintendo 64 games may slow down in places (nr-lqpd)", () => {
        const el = document.createElement("div");
        renderNews(el, NEWS_TEXT, "glide");
        expect(el.getAttribute("aria-label")).toBe(
            "This is NESER - Nintendo Emulation System Engine in Rust - an NES, SNES, GB, CGB, and GBA emulator designed for both desktop and web play. The aim is set for hardware accuracy, and it shoots pretty close to the target. Nintendo 64 support is experimental, and games may slow down in places. The web frontend supports network play for two players using WebRTC, either via a direct connection (if possible) or using a TURN server in Sweden. Happy gaming!"
        );
    });

    it("Given the release news, When drawn, Then each letter is its own span numbered for the wave, spaces kept", () => {
        const el = document.createElement("div");
        renderNews(el, "Hi you", "wave");
        const spans = [...el.querySelectorAll("span")];
        expect(spans.map((s) => s.textContent)).toEqual(["H", "i", " ", "y", "o", "u"]);
        expect(spans[3].style.getPropertyValue("--i")).toBe("3");
        expect(el.getAttribute("aria-label")).toBe("Hi you");
        expect(el.classList.contains("library-news-glide")).toBe(false);
    });

    it("Given a browser without a graphics card, When drawn, Then the news is one straight line, said once", () => {
        const el = document.createElement("div");
        renderNews(el, "Hi you", "glide");
        const spans = [...el.querySelectorAll("span")];
        expect(spans.map((s) => s.textContent)).toEqual(["Hi you"]);
        expect(spans[0].getAttribute("aria-hidden")).toBe("true");
        expect(el.getAttribute("role")).toBe("marquee");
        expect(el.getAttribute("aria-label")).toBe("Hi you");
        expect(el.classList.contains("library-news-glide")).toBe(true);
    });
});

describe("the library's markup", () => {
    const page = () => {
        const html = readFileSync(resolve(dirname(fileURLToPath(import.meta.url)), "../../index.html"), "utf8");
        return new DOMParser().parseFromString(html, "text/html");
    };

    it("Given the page, When it opens, Then the library shows and there is no sidebar", () => {
        const doc = page();
        expect(doc.querySelector("main")!.dataset.view).toBe("library");
        expect(doc.querySelector("aside, .drawer")).toBeNull();
        expect(doc.getElementById("library-title")!.textContent).toBe("Drop a game anywhere to play");
    });

    it("Given the library, When reading how a game is picked, Then a file chooser, a search, the system chips and the list are there", () => {
        const doc = page();
        const library = doc.getElementById("library")!;
        expect(library.querySelector("#library-choose")!.textContent).toBe("Choose a file…");
        expect(library.querySelector("#rom")).not.toBeNull();
        expect(library.querySelector("#library-search")!.getAttribute("aria-label")).toBe("Search the bundled test ROMs");
        // The page holds All; the consoles' buttons are drawn after it from the console table.
        expect([...library.querySelectorAll("#library-systems button")].map((b) => b.textContent)).toEqual(["All"]);
        expect(library.querySelector("#library-list")).not.toBeNull();
        expect(library.querySelector("#library-back")!.textContent).toBe("Back to the game");
    });

    it("Given the top bar, When reading it, Then a Library button opens the library", () => {
        const button = page().querySelector("header #library-open")!;
        expect(button.textContent).toBe("Library");
        expect(button.getAttribute("aria-controls")).toBe("library");
    });
});
