import type { ConsoleKind } from "../console/consoles";
import type { RomListEntry } from "../rom/rom_list";
import { consoleName, gameTitle } from "./game_title";

/** One bundled game in the library. */
export type LibraryRom = { title: string; file: string; path: string; url: string; system: string };
/** The bundled games of one folder, in name order. */
export type LibraryGroup = { folder: string; roms: LibraryRom[] };
/** The library's system chips: everything, or one family (GB includes Game Boy Color). */
export type LibrarySystem = "all" | "NES" | "GB" | "GBA" | "SNES" | "N64";

/** Groups the bundled ROMs by folder; a file whose system is unknown is left out. */
export function groupLibrary(entries: RomListEntry[], kindFor: (name: string) => ConsoleKind | null): LibraryGroup[] {
    const byFolder = new Map<string, LibraryRom[]>();
    for (const { path, url } of entries) {
        const kind = kindFor(path);
        if (!kind) continue;
        const slash = path.lastIndexOf("/");
        const folder = slash >= 0 ? path.slice(0, slash) : "";
        const { system, title, file } = gameTitle(path, kind);
        const roms = byFolder.get(folder) ?? [];
        roms.push({ title, file, path, url, system });
        byFolder.set(folder, roms);
    }
    return [...byFolder.entries()]
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([folder, roms]) => ({ folder, roms: roms.sort((a, b) => a.file.localeCompare(b.file)) }));
}

/** The groups that still hold a game matching the search (name or folder) and the system chip. */
export function filterLibrary(groups: LibraryGroup[], { query, system }: { query: string; system: LibrarySystem }): LibraryGroup[] {
    const needle = query.trim().toLowerCase();
    const inSystem = (rom: LibraryRom) => system === "all" || rom.system === system || (system === "GB" && rom.system === "GBC");
    return groups
        .map((group) => ({
            folder: group.folder,
            roms: group.roms.filter((rom) => inSystem(rom) && (needle === "" || rom.path.toLowerCase().includes(needle))),
        }))
        .filter((group) => group.roms.length > 0);
}

/**
 * Draws the groups into `list`: a heading per folder over one button per game. With nothing to show,
 * one line says so, naming the pressed console by its button's own word (none for All).
 */
export function renderLibrary(
    list: HTMLElement,
    groups: LibraryGroup[],
    query: string,
    system: LibrarySystem,
    onPick: (rom: LibraryRom) => void
): void {
    if (groups.length === 0) {
        const empty = document.createElement("p");
        empty.className = "library-empty";
        const roms = system === "all" ? "test ROMs" : `${system} test ROMs`;
        empty.textContent = query.trim() ? `No ${roms} match “${query.trim()}”.` : `No ${roms} are bundled with this build.`;
        list.replaceChildren(empty);
        return;
    }
    list.replaceChildren(
        ...groups.map((group) => {
            const section = document.createElement("div");
            section.className = "library-group";
            if (group.folder) {
                const title = document.createElement("div");
                title.className = "library-group-title";
                title.textContent = group.folder;
                section.append(title);
            }
            for (const rom of group.roms) {
                const item = document.createElement("button");
                item.type = "button";
                item.className = "library-item";
                item.dataset.path = rom.path;
                const badge = document.createElement("span");
                badge.className = "sys-badge";
                badge.dataset.system = rom.system;
                badge.textContent = rom.system;
                const consoleLabel = consoleName(rom.system);
                const name = document.createElement("span");
                name.className = "library-item-name";
                name.textContent = rom.title;
                const extension = document.createElement("span");
                extension.className = "library-item-ext";
                extension.textContent = rom.file.slice(rom.title.length);
                item.append(badge, name, extension);
                if (consoleLabel) {
                    const named = document.createElement("small");
                    named.className = "library-item-console";
                    named.textContent = consoleLabel;
                    item.append(named);
                }
                item.addEventListener("click", () => onPick(rom));
                section.append(item);
            }
            return section;
        })
    );
}

/** The wave bobs every letter as the news scrolls by; the glide moves it as one straight line. */
export type NewsLook = "wave" | "glide";

/** What the library's scrolling text says. */
export const NEWS_TEXT = "This is NESER - Nintendo Emulation System Engine in Rust - an NES, SNES, GB, CGB, and GBA emulator designed for both desktop and web play. The aim is set for hardware accuracy, and it shoots pretty close to the target. Nintendo 64 support is experimental, and games may slow down in places. The web frontend supports network play for two players using WebRTC, either via a direct connection (if possible) or using a TURN server in Sweden. Happy gaming!";

/** The release news. For the wave, one span per letter, numbered for the CSS animation. */
export function renderNews(el: HTMLElement, text: string, look: NewsLook): void {
    // A marquee is the role for text that scrolls by; its name is the whole sentence.
    el.setAttribute("role", "marquee");
    el.setAttribute("aria-label", text);
    el.classList.toggle("library-news-glide", look === "glide");
    // A real space: kept wide by the CSS while the news scrolls, and a place to wrap when still.
    const pieces = look === "wave" ? [...text] : [text];
    el.replaceChildren(
        ...pieces.map((piece, index) => {
            const span = document.createElement("span");
            span.textContent = piece;
            span.style.setProperty("--i", String(index));
            span.setAttribute("aria-hidden", "true");
            return span;
        })
    );
}
