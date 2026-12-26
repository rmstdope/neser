import { CONSOLE_KINDS, CONSOLES, type ConsoleKind } from "../console/consoles";

/** The console's full name where a badge's short one is not enough (a card's tip): the Nintendo 64's (nr-yjxh.1). */
export function consoleName(system: string): string | undefined {
    return CONSOLE_KINDS.map((kind) => CONSOLES[kind]).find((profile) => profile.label === system)?.fullName ?? undefined;
}

/** Makes `badge` the badge that says `system`, in that system's colour. */
export function paintBadge(badge: HTMLElement, system: string): void {
    const badges = CONSOLE_KINDS.flatMap((kind) => [CONSOLES[kind], CONSOLES[kind].colorVariant ?? []].flat());
    badge.textContent = system;
    badge.dataset.system = system;
    badge.style.backgroundColor = badges.find(({ label }) => label === system)?.badgeColor ?? "";
}

/**
 * What the top bar shows for the running game: its system badge, its name, and the file it came from.
 * `isColor` is the core's word on whether a Game Boy game runs in colour; without it the file's
 * extension decides, as it must for a game that is not running.
 */
export function gameTitle(romName: string, kind: ConsoleKind, isColor?: boolean): { system: string; title: string; file: string } {
    const file = romName.slice(romName.lastIndexOf("/") + 1);
    const dot = file.lastIndexOf(".");
    const title = dot > 0 ? file.slice(0, dot) : file;
    const extension = dot > 0 ? file.slice(dot + 1).toLowerCase() : "";
    const color = isColor ?? (extension === "gbc" || extension === "cgb");
    const { label, colorVariant } = CONSOLES[kind];
    const system = color && colorVariant ? colorVariant.label : label;
    return { system, title, file };
}
