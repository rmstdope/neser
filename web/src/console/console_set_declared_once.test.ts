import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, sep } from "node:path";
import { describe, expect, it } from "vitest";
import { CONSOLE_KINDS } from "./consoles";

const WEB = join(__dirname, "..", "..");
const TABLE = "src/console/consoles.ts";

/** One console's name in quotes, in any case. */
const NAME = `["'](?:${CONSOLE_KINDS.join("|")})["']`;
/**
 * A second list of consoles: two names side by side in a union or an array, two rows keyed by a
 * console, or two buttons or style rules picked out by console in markup or a stylesheet.
 */
const CONSOLE_LIST = new RegExp(
    [
        `${NAME}\\s*[|,]\\s*${NAME}`,
        `\\b(?:console|kind|system)\\s*:\\s*${NAME}[^\\n]*\\n?[^\\n]*?\\b(?:console|kind|system)\\s*:\\s*${NAME}`,
        `data-(?:system|console)=${NAME}[^]{0,200}?data-(?:system|console)=${NAME}`,
    ].join("|"),
    "i"
);

/**
 * The two sets of consoles that are not the web's set, each allowed only as written here:
 * network play's (part of its wire format, and each console needs work in the host to join it),
 * and the hardware an autorun file can record, where the Game Boy Color is its own.
 */
const OTHER_SETS: Record<string, string> = {
    "src/netplay/game_package.ts": 'export const NETPLAY_KINDS = ["nes", "snes"]',
    "src/rom/autorun_file.ts": 'const RUN_SYSTEMS = ["nes", "gb", "cgb", "gba", "snes"]',
};

function sourceFiles(dir: string): string[] {
    return readdirSync(dir).flatMap((name) => {
        const path = join(dir, name);
        if (statSync(path).isDirectory()) return sourceFiles(path);
        return name.endsWith(".ts") && !/\.(test|fixture)\.ts$/.test(name) ? [path] : [];
    });
}

describe("the set of consoles", () => {
    it("is declared only in the console table", () => {
        const files = [...sourceFiles(join(WEB, "src")), join(WEB, "index.html"), join(WEB, "main.css")];
        const offenders = files
            .map((path) => relative(WEB, path).split(sep).join("/"))
            .filter((file) => file !== TABLE)
            .filter((file) => CONSOLE_LIST.test(readFileSync(join(WEB, file), "utf8").replace(OTHER_SETS[file] ?? "", "")));
        expect(offenders).toEqual([]);
    });

    it.each([
        'type Kind = "nes" | "gb";',
        'export type LibrarySystem = "all" | "NES" | "GB";',
        'const tall = ["snes", "n64"];',
        "if (['gba', 'N64'].includes(kind)) return;",
        '[{ console: "nes", label: "NES" },\n    { console: "gb", label: "GB" }]',
        '<button data-system="NES">NES</button>\n<button data-system="GB">GB</button>',
        '.sys-badge[data-system="SNES"] {}\n.sys-badge[data-system="N64"] {}',
    ])("is recognised when listed again as %s", (source) => {
        expect(CONSOLE_LIST.test(source)).toBe(true);
    });

    it.each(['if (kind === "gb" || kind === "gba") return;', 'const system = isColor ? "cgb" : "gb";'])(
        "is not seen in a check of particular consoles: %s",
        (source) => {
            expect(CONSOLE_LIST.test(source)).toBe(false);
        }
    );
});
